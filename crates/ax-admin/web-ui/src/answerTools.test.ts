import assert from 'node:assert/strict';
import { test } from 'node:test';
import { argsFor, CATALOG, CATALOG_INTENTS, cliFor, factTools, toolChoices, toolsFromModel, validateCall } from './answerTools.ts';
import { INTENTS, planCalls, type IntentId } from './askAx.ts';

const NOW = Date.parse('2026-12-12T10:00:00');

test('the catalogue is generated from the registry and covers every intent', () => {
  assert.deepEqual([...CATALOG_INTENTS], INTENTS.map((i) => i.id));
  for (const i of INTENTS) assert.ok(factTools(i.id).length > 0, `no tool for ${i.id}`);
  for (const t of factTools()) assert.ok(t.answers && t.inputSchema && (t.intents ?? []).length > 0, t.name);
  assert.ok(CATALOG.some((t) => t.kind === 'action') && CATALOG.some((t) => t.kind === 'internal'));
});

const QUESTIONS = [
  'wat heb ik gisteren gedaan?', 'welke bestanden zijn vandaag aangepast', 'hoeveel tijd heb ik gisteren besteed?',
  'wat zat er in commit 5cfaca1?', 'What did PR #42 change?', 'welke sessies liepen er?', 'wat hebben we besloten over opslag?',
  'wat staat er in het projectgeheugen?', 'wie roept record_payment aan?', 'what breaks if I change `Ledger::total`?',
  'where is record_payment?', 'welke regels gelden?', 'hoeveel tokens heeft ax bespaard?', 'is de index bijgewerkt?', 'welke specs zijn goedgekeurd?',
];

test('action and internal tools are never reachable from the answer path', () => {
  for (const q of QUESTIONS) {
    for (const call of planCalls(INTENTS.map((i) => i.id as IntentId), q, NOW)) {
      const v = validateCall(call.tool, call.args);
      assert.ok(v.ok, `${q}: ${call.tool} ${JSON.stringify(call.args)} -> ${v.ok ? '' : v.error}`);
    }
  }
  assert.match((validateCall('ax_remember', { title: 'x' }) as { error: string }).error, /an action/);
  assert.match((validateCall('ax_preflight', {}) as { error: string }).error, /internal/);
  assert.match((validateCall('ax_project_memory', { action: 'set', topic: 'x' }) as { error: string }).error, /only list, get, preflight read/);
  assert.match((validateCall('ax_project_memory', {}) as { error: string }).error, /only/);
  assert.match((validateCall('ax_callers', {}) as { error: string }).error, /symbol is required/);
  assert.match((validateCall('ax_logs', { limit: 'ten' }) as { error: string }).error, /limit must be/);
  assert.deepEqual(validateCall('ax_logs', { limit: 5, bogus: 1 }), { ok: true, args: { limit: 5 } });
  assert.equal(validateCall('ax_nope', {}).ok, false);
});

test('the model picks numbered tools; ax fills and checks the arguments', () => {
  const choices = toolChoices(new Set(['ax_status', 'ax_callers', 'ax_logs', 'ax_remember']));
  assert.deepEqual(choices.tools, ['ax_callers', 'ax_logs', 'ax_status']);
  assert.deepEqual(toolsFromModel('Use [1] and [3], not [7].', choices.tools), ['ax_callers', 'ax_status']);
  assert.deepEqual(argsFor('ax_callers', 'who calls it', ['record_payment']), { symbol: 'record_payment' });
  assert.equal(argsFor('ax_callers', 'who calls it', []), null);
  assert.equal(argsFor('ax_remember', 'q', []), null);
  assert.deepEqual(argsFor('ax_project_memory', 'release', []), { action: 'list', prompt: 'release' });
  assert.deepEqual(cliFor('ax_callers', { symbol: 'a' }), { command: 'ax callers', tool: `ax tool ax_callers --args '{"symbol":"a"}'` });
});

test('a fact tool whose actions all write is called without one', () => {
  assert.equal(validateCall('ax_history', { since: '2026-12-11' }).ok, true);
  assert.equal(validateCall('ax_history', { action: 'import', path: '/tmp/x.zip' }).ok, false);
  assert.equal(validateCall('ax_intel', { action: 'earlier_work', prompt: 'release' }).ok, true);
  assert.equal(validateCall('ax_intel', { action: 'promote' }).ok, false);
});
