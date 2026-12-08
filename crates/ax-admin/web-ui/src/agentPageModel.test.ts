import assert from 'node:assert/strict';
import { test } from 'node:test';
import { AGENT_PAGE_TABS, AGENT_TEXT, agentBody, agentSource, globalAgents, runTabsState } from './agentPageModel.ts';
import { stateOf } from './viewState.ts';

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

test('fix batch RD-3: a failed read of the agent text is an error, never "No text."', () => {
  const refused = { result: { text: 'agent store locked', structuredContent: null, isError: true }, error: null, loading: false };
  assert.deepEqual(stateOf(refused, AGENT_TEXT), { state: 'failed', message: 'agent store locked' });
  const dropped = { result: null, error: 'Failed to fetch', loading: false };
  assert.deepEqual(stateOf(dropped, AGENT_TEXT), { state: 'unavailable', message: 'Failed to fetch' });
  const blank = { result: { text: '', structuredContent: { name: 'a', body: '  ' }, isError: false }, error: null, loading: false };
  assert.equal(stateOf(blank, AGENT_TEXT).state, 'empty');
  const written = { result: { text: '', structuredContent: { name: 'a', body: 'Review it.' }, isError: false }, error: null, loading: false };
  assert.equal(stateOf(written, AGENT_TEXT).state, 'ready');
  assert.equal(agentBody(written.result.structuredContent), 'Review it.');
  assert.equal(agentBody(null), '');
  assert.equal(agentBody({ body: 3 }), '');
});
