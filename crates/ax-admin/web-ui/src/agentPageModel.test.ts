import assert from 'node:assert/strict';
import { test } from 'node:test';
import { AGENT_PAGE_TABS, agentSource, globalAgents, runTabsState } from './agentPageModel.ts';

test('SPEC-07 U6: the one Agents page has Definition, Run, Schedules, History and Logs', () => {
  assert.deepEqual([...AGENT_PAGE_TABS], ['Definition', 'Run', 'Schedules', 'History', 'Logs']);
});

test('SPEC-07 U6/C1: the run tabs need the tool and the module; off shows the off panel, never a call', () => {
  assert.equal(runTabsState({ tool: false, module: true }), 'no-grant');
  assert.equal(runTabsState({ tool: true, module: false }), 'off');
  assert.equal(runTabsState({ tool: false, module: false }), 'no-grant');
  assert.equal(runTabsState({ tool: true, module: true }), 'on');
});

test('U6: the source shows every field and the text, in the order Ax keeps them', () => {
  const text = agentSource({ name: 'spec-validator', description: 'Checks specs', tools: ['Read', 'Grep'], maxTurns: 5, enabled: true, permissions: { gitPush: false } }, 'You are a validator.');
  assert.equal(text, [
    '---',
    'name: spec-validator',
    'description: Checks specs',
    'tools: ["Read","Grep"]',
    'maxTurns: 5',
    'enabled: true',
    'permissions: {"gitPush":false}',
    '---',
    '',
    'You are a validator.',
  ].join('\n'));
  // A text value that would read as something else is quoted.
  assert.match(agentSource({ description: 'a: b', model: '' }, ''), /description: "a: b"\nmodel: ""/);
  assert.equal(agentSource(null, 'Only text.'), 'Only text.');
});

test('U6: global agents come from the orchestration list, project agents do not', () => {
  const rows = globalAgents({ agents: [
    { id: 'shared-reviewer', scope: 'global', name: 'Shared reviewer', status: 'enabled', version: 2 },
    { id: 'local', scope: 'project', name: 'Local', status: 'enabled', version: 1 },
  ] });
  assert.deepEqual(rows.map((row) => [row.id, row.name, row.status]), [['shared-reviewer', 'Shared reviewer', 'enabled']]);
  assert.deepEqual(globalAgents(null), []);
});
