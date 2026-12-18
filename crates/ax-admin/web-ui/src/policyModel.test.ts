import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  NO_FILTER, countItems, isPending, isRejected, draftFrom, draftProblem, filterFrom, filterItems, groupOptions, groupsFrom, itemArgument, resolveGroup, rulesFrom,
  sectionsOf, skillsFrom, sortItems, summaryOf, withGroups, readOnlyReason, agentArgument, agentDraftFrom, agentDraftProblem, agentsFrom, freeAgentName, groupFound, hostCopyNote, importEffect, privateAgentsFrom, countAgents, exportNote, filterAgents, toolsOf, scopeName, scopeReach, wideScopesFrom } from './policyModel.ts';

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
  assert.deepEqual(countItems(rules), { total: 3, enabled: 2, disabled: 1, critical: 1, always: 1, pending: 0 });
});

test('items that wait for approval are counted, marked and filtered (F-007)', () => {
  const rules = rulesFrom({
    rules: [
      { id: 'waits', level: 'WARNING', enabled: true, status: 'pending', body: 'x' },
      { id: 'waits-too', level: 'INFO', enabled: true, status: 'Pending', body: 'x' },
      { id: 'live', level: 'INFO', enabled: true, status: 'approved', body: 'x' },
      { id: 'no', level: 'INFO', enabled: true, status: 'rejected', body: 'x' },
      { id: 'plain', level: 'INFO', enabled: true, body: 'x' },
    ],
  });
  const pending = { ...NO_FILTER, review: 'pending' as const };
  assert.deepEqual(filterItems(rules, pending).map((r) => r.id).sort(), ['waits', 'waits-too']);
  assert.equal(countItems(rules).pending, 2);
  assert.equal(isPending(rules[0]!), true);
  assert.equal(isPending(rules[2]!), false);
  assert.equal(isRejected(rules[3]!), true);
  // An item approved under the Pending filter stays listed while kept.
  assert.deepEqual(filterItems(rules, pending, new Set(['live'])).map((r) => r.id).sort(), ['live', 'waits', 'waits-too']);
  // A stored filter from before the review filter lists everything.
  assert.equal(filterItems(rules, filterFrom({ text: '', level: 'all', state: 'all', scope: 'all', group: 'all' } as never)).length, 5);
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

test('agentsFrom reads a full answer and survives malformed fields', () => {
  const full = agentsFrom({
    agents: [
      { name: 'spec-validator', description: 'Validates.', model: 'sonnet', tools: 'Read, Grep, Glob', maxTurns: 30, enabled: true, status: 'approved', scope: 'project', export: { state: 'written', path: '.claude/agents/spec-validator.md' } },
      { name: 'clash', description: 'In the way.', tools: ['Read', ' Edit '], enabled: false, export: { state: 'conflict', path: '.claude/agents/clash.md', reason: 'not written by Ax' } },
    ],
    unmanaged: [{ name: 'website-maintainer', path: '.claude/agents/website-maintainer.md' }],
    problems: [{ path: '.agents/agents/broken.md', reason: 'frontmatter: bad' }, null, { path: 7 }],
  });
  assert.deepEqual(full.problems, [{ path: '.agents/agents/broken.md', reason: 'frontmatter: bad' }]);
  assert.equal(full.agents.length, 2);
  assert.deepEqual(full.agents[0], { name: 'spec-validator', description: 'Validates.', model: 'sonnet', tools: ['Read', 'Grep', 'Glob'], maxTurns: 30, enabled: true, status: 'approved', scope: 'project', exportState: 'written', exportPath: '.claude/agents/spec-validator.md', exportReason: '', shadowedBy: '' });
  assert.deepEqual(full.agents[1]?.tools, ['Read', 'Edit']);
  assert.equal(full.agents[1]?.exportState, 'conflict');
  assert.equal(full.agents[1]?.exportReason, 'not written by Ax');
  assert.equal(full.agents[1]?.enabled, false);
  assert.deepEqual(full.unmanaged, [{ name: 'website-maintainer', path: '.claude/agents/website-maintainer.md' }]);
  assert.deepEqual(countAgents(full.agents), { total: 2, enabled: 1, disabled: 1, conflicts: 1 });

  // Malformed: nothing throws, bad rows are left out, bad fields take a default.
  for (const bad of [null, undefined, 'text', 42, [], { agents: 'no', unmanaged: 7 }]) assert.deepEqual(agentsFrom(bad), { agents: [], privateAgents: [], unmanaged: [], found: [], problems: [] });
  const odd = agentsFrom({ agents: [null, 3, {}, { name: 7 }, { name: 'ok', description: 5, model: {}, tools: 9, maxTurns: '30', enabled: 'yes', export: 'written' }], unmanaged: [null, { path: 'x' }, { name: 'a' }] });
  assert.deepEqual(odd.agents, [{ name: 'ok', description: '', model: '', tools: [], maxTurns: null, enabled: true, status: 'approved', scope: 'project', exportState: 'none', exportPath: '', exportReason: '', shadowedBy: '' }]);
  assert.deepEqual(odd.unmanaged, [{ name: 'a', path: '' }]);
  assert.deepEqual(agentsFrom({ agents: [{ name: 'x', export: { state: 'weird' } }, { name: 'y', maxTurns: 1.5 }, { name: 'z', maxTurns: 0 }] }).agents.map((a) => [a.exportState, a.maxTurns]), [['none', null], ['none', null], ['none', null]]);
  assert.deepEqual(toolsOf('Read,  Grep ,'), ['Read', 'Grep']);
});

test('agents filter by text and state, and keep a row that was just switched', () => {
  const { agents } = agentsFrom({ agents: [
    { name: 'b-agent', description: 'Reviews code', model: 'opus', tools: 'Read', enabled: true },
    { name: 'a-agent', description: 'Writes docs', tools: 'Edit', enabled: false },
  ] });
  assert.deepEqual(filterAgents(agents, '', 'all').map((a) => a.name), ['a-agent', 'b-agent']);
  assert.deepEqual(filterAgents(agents, 'OPUS', 'all').map((a) => a.name), ['b-agent']);
  assert.deepEqual(filterAgents(agents, 'edit', 'all').map((a) => a.name), ['a-agent']);
  assert.deepEqual(filterAgents(agents, '', 'enabled').map((a) => a.name), ['b-agent']);
  assert.deepEqual(filterAgents(agents, '', 'disabled').map((a) => a.name), ['a-agent']);
  assert.deepEqual(filterAgents(agents, '', 'enabled', new Set(['a-agent'])).map((a) => a.name), ['a-agent', 'b-agent']);
});

test('an agent draft keeps the keys the form does not show and refuses bad input', () => {
  const draft = agentDraftFrom({ name: 'spec-validator', description: 'Validates.', tools: ['Read', 'Grep'], model: 'sonnet', maxTurns: 30, enabled: false, status: 'approved', scope: 'project', color: 'blue', nested: { a: 1 } }, 'You are ...');
  assert.equal(draft.tools, 'Read, Grep');
  assert.equal(draft.maxTurns, '30');
  assert.equal(draft.enabled, false);
  assert.equal(agentDraftProblem(draft), null);
  const arg = agentArgument({ ...draft, tools: 'Read, Glob', description: ' Checks. ' });
  assert.deepEqual(arg, { frontmatter: { color: 'blue', nested: { a: 1 }, status: 'approved', name: 'spec-validator', description: 'Checks.', enabled: false, scope: 'project', tools: ['Read', 'Glob'], model: 'sonnet', maxTurns: 30 }, body: 'You are ...' });

  // Tools written as one text stay one text; empty fields are left out.
  const plain = agentArgument({ ...agentDraftFrom({ name: 'x', description: 'd', tools: 'Read, Grep' }, 'b'), model: ' ', maxTurns: '' });
  assert.deepEqual(plain.frontmatter, { name: 'x', description: 'd', enabled: true, scope: 'project', tools: 'Read, Grep' });
  assert.deepEqual(agentArgument({ ...agentDraftFrom(null, 'b'), name: 'x', description: 'd' }).frontmatter, { name: 'x', description: 'd', enabled: true, scope: 'project' });

  const base = { ...agentDraftFrom(null, 'text'), name: 'ok', description: 'd' };
  assert.equal(agentDraftProblem(base), null);
  assert.match(agentDraftProblem({ ...base, name: ' ' }) ?? '', /name/);
  for (const name of ['Upper', 'has space', 'under_score', '../x', 'a/b', 'x'.repeat(65)]) assert.match(agentDraftProblem({ ...base, name }) ?? '', /a-z, 0-9 and -/, name);
  assert.equal(agentDraftProblem({ ...base, name: 'x'.repeat(64) }), null);
  assert.match(agentDraftProblem({ ...base, description: ' ' }) ?? '', /description/);
  for (const maxTurns of ['0', '-1', '1.5', 'ten', '1e3']) assert.match(agentDraftProblem({ ...base, maxTurns }) ?? '', /Max turns/, maxTurns);
  assert.equal(agentDraftProblem({ ...base, maxTurns: ' 12 ' }), null);
  assert.match(agentDraftProblem({ ...base, body: '  ' }) ?? '', /instructions/);
});

test('an untouched tools list keeps items with a comma; the change notes follow the server', () => {
  const draft = agentDraftFrom({ name: 'x', description: 'd', tools: ['Bash(git log, git diff)', 'Read'] }, 'b');
  assert.deepEqual(agentArgument(draft).frontmatter.tools, ['Bash(git log, git diff)', 'Read']);
  assert.deepEqual(agentArgument({ ...draft, tools: 'Read, Grep' }).frontmatter.tools, ['Read', 'Grep']);

  assert.deepEqual(exportNote({ export: { state: 'written', path: '.claude/agents/x.md' } }), { conflict: false, text: 'It is in .claude/agents/x.md.' });
  assert.deepEqual(exportNote({ export: { state: 'none', reason: 'no Claude Code folder in this project' } }), { conflict: false, text: 'Not in the IDE folder: no Claude Code folder in this project.' });
  assert.deepEqual(exportNote({ export: { state: 'none' } }), { conflict: false, text: 'It is not in the IDE folder.' });
  assert.deepEqual(exportNote({ export: { state: 'conflict', reason: 'mine' } }), { conflict: true, text: 'mine' });
  assert.equal(exportNote(null).conflict, false);
});

test('found agent files are read, grouped by source and named', () => {
  const { found } = agentsFrom({ found: [
    { source: 'project', sourceLabel: 'Claude Code, this project', path: '.claude/agents/team/Code_Reviewer.md', name: 'code-reviewer', declaredName: 'Code Reviewer', description: 'Reviews', state: 'new' },
    { source: 'cursor', sourceLabel: 'Cursor', path: '.cursor/agents/helper.md', name: 'helper', description: 'Helps', state: 'conflict', reason: 'policy has another agent named helper' },
    { source: 'project', sourceLabel: 'Claude Code, this project', path: '.claude/agents/planner.md', name: 'planner', state: 'weird' },
    { source: 'user', path: '~/.claude/agents/broken.md', name: 'broken', state: 'unreadable', reason: 'the file is not UTF-8 text' },
    null, { name: 'no-path' }, { path: 'x.md' },
  ] });
  assert.equal(found.length, 4);
  assert.deepEqual(found.map((f) => f.state), ['new', 'conflict', 'new', 'unreadable']);
  assert.equal(found[0]!.declaredName, 'Code Reviewer');
  assert.deepEqual(groupFound(found).map((g) => [g.label, g.files.length]), [['Claude Code, this project', 2], ['Cursor', 1], ['user', 1]]);
  assert.equal(importEffect(found[0]!), 'Moves to .claude/agents/code-reviewer.md, where Ax writes its agents.');
  assert.equal(importEffect(found[1]!), 'Copied into policy. .cursor/agents/helper.md stays as it is.');
  assert.equal(importEffect(found[2]!), 'Ax manages this file from now on.');
  assert.equal(freeAgentName('helper', ['other']), 'helper');
  assert.equal(freeAgentName('helper', ['helper', 'helper-2']), 'helper-3');
  assert.equal(freeAgentName('x'.repeat(64), ['x'.repeat(64)]).length, 64);
});

test('A1: the scopes a connection may change besides the project come from the server', () => {
  const answer = { can: { read: true, manage: true, appoint: true }, policyScopes: ['company', 'workspace', 'private_user', 'private_project'] };
  assert.deepEqual(wideScopesFrom(answer), ['company', 'workspace', 'private_user', 'private_project']);
  // Without the capability, on an older server, or from anything unreadable: none.
  assert.deepEqual(wideScopesFrom({ ...answer, can: { manage: false } }), []);
  assert.deepEqual(wideScopesFrom({ can: { manage: true } }), []);
  assert.deepEqual(wideScopesFrom({ can: { manage: true }, policyScopes: 'company' }), []);
  assert.deepEqual(wideScopesFrom({ can: { manage: true }, policyScopes: ['project', '', 7, 'company'] }), ['company']);
  for (const raw of [null, undefined, 'x', [], {}]) assert.deepEqual(wideScopesFrom(raw), []);
});

test('C1: an item of another scope is writable only where the server lists its scope', () => {
  const wide = ['company', 'private_user'];
  assert.equal(readOnlyReason({ scope: 'private_user', kind: 'rule' }, wide), null);
  assert.equal(readOnlyReason({ scope: 'company', kind: 'skill' }, wide), null);
  assert.match(readOnlyReason({ scope: 'workspace', kind: 'rule' }, wide) ?? '', /the workspace scope/);
  assert.match(readOnlyReason({ scope: 'private_user', kind: 'rule' }, []) ?? '', /right to change global policy/);
  assert.equal(readOnlyReason({ scope: 'project', kind: 'rule' }, []), null);
});

test('C2: a save names the scope of the item, the project unless told otherwise', () => {
  const draft = { ...draftFrom(null, 'Body'), id: 'r1' };
  assert.equal(itemArgument('rule', draft).frontmatter.scope, 'project');
  assert.equal(itemArgument('rule', draft, 'private_user').frontmatter.scope, 'private_user');
  assert.equal(itemArgument('skill', { ...draft, description: 'd' }, 'company').frontmatter.scope, 'company');
});

test('C3: a scope is named and its reach is said in words', () => {
  assert.equal(scopeName('private_user'), 'Private, user');
  assert.equal(scopeName('company'), 'Company');
  assert.equal(scopeName('odd'), 'odd');
  assert.match(scopeReach('company'), /every project on the computer/);
  assert.match(scopeReach('private_user'), /never shared through git/);
  assert.equal(scopeReach('project'), 'this project');
  assert.equal(scopeReach('odd'), 'the odd scope');
});

test('T-015: personal agents are listed with their scope, their Copilot copy and the project agent they shadow', () => {
  const list = agentsFrom({
    agents: [{ name: 'vlk-rfr', description: 'Project copy', shadowedBy: 'private_user' }, { name: 'other', description: 'x' }],
    private: [
      { name: 'zeta', description: 'Mine', enabled: false, path: '~/.ax/private_policy/agents/zeta.md', exports: [] },
      { name: 'vlk-rfr', description: 'Private rewrite', path: '~/.ax/private_policy/agents/vlk-rfr.md', shadows: true,
        exports: [{ host: 'copilot', path: '~/.copilot/agents/vlk-rfr.agent.md', state: 'unchanged' }, { path: '' }] },
      null, { name: 3 },
    ],
  });
  assert.equal(list.agents[0]?.shadowedBy, 'private_user');
  assert.equal(list.agents[1]?.shadowedBy, '');
  assert.deepEqual(list.privateAgents.map((a) => [a.name, a.shadows, a.enabled]), [['vlk-rfr', true, true], ['zeta', false, false]]);
  assert.deepEqual(list.privateAgents[0]?.hostCopies, [{ host: 'copilot', path: '~/.copilot/agents/vlk-rfr.agent.md', state: 'unchanged', reason: '' }]);
  assert.deepEqual(privateAgentsFrom('no'), []);
  assert.equal(hostCopyNote({ host: 'copilot', path: '~/.copilot/agents/a.agent.md', state: 'unchanged', reason: '' }).tone, 'ok');
  assert.match(hostCopyNote({ host: 'copilot', path: 'p', state: 'conflict', reason: 'hand-written' }).text, /hand-written/);
  assert.equal(hostCopyNote({ host: 'copilot', path: 'p', state: 'missing', reason: '' }).tone, 'warn');
  assert.match(importEffect({ source: 'copilot-user', sourceLabel: '', path: '~/.copilot/agents/a.agent.md', name: 'a', declaredName: '', description: '', state: 'new', reason: '' }), /personal agent in ~\/\.ax\/private_policy\/agents\/a\.md/);
});
