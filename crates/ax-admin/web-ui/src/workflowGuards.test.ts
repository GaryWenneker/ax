import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  designEdges, designNodes, guardLabel, guardMode, guardOp, guardValueText, outputFields, readGuardValue, shownWorkflow, type WorkflowDoc,
} from './workflowDesign.ts';

// Review round 1 of SPEC-10 (U1, U2, U4): the guard the designer edits says
// what is stored, and a stored workflow opens with the keys ax left out.

test('the guard mode is what is stored: a field key makes a field guard, also while the field is empty', () => {
  assert.equal(guardMode(null), 'none');
  assert.equal(guardMode({ node: 'a', outcome: 'failed' }), 'outcome');
  assert.equal(guardMode({ node: 'a', is: 'completed' }), 'outcome');
  assert.equal(guardMode({ node: 'a', field: '' }), 'field');
  assert.equal(guardMode({ node: 'a', field: 'score', op: 'ge', value: 3 }), 'field');
});

test('a field guard without a field is labelled as an incomplete field guard, never as an outcome', () => {
  assert.equal(guardLabel({ node: 'a', field: '', op: 'eq', value: '' }), 'if a.(no field chosen) = ""');
  assert.equal(guardLabel({ node: 'a', field: '' }), 'if a.(no field chosen) exists');
  const doc: WorkflowDoc = { id: 'w', nodes: [{ id: 'a', kind: 'approval' }, { id: 'b', kind: 'approval', needs: ['a'], when: { node: 'a', field: '', op: 'eq', value: '' } }] };
  assert.equal(designEdges(doc)[0]!.label, 'if a.(no field chosen) = ""');
});

test('the comparison of a field guard is the server\'s: op, else eq with a value, else exists', () => {
  assert.equal(guardOp({ node: 'a', field: 'x' }), 'exists');
  assert.equal(guardOp({ node: 'a', field: 'x', value: 1 }), 'eq');
  assert.equal(guardOp({ node: 'a', field: 'x', op: 'gt', value: 1 }), 'gt');
  assert.equal(guardLabel({ node: 'a', field: 'x' }), 'if a.x exists');
});

test('a guard value is JSON when it reads as JSON, else text; and it shows as it was typed', () => {
  assert.equal(readGuardValue('ok'), 'ok');
  assert.equal(readGuardValue('3'), 3);
  assert.equal(readGuardValue('true'), true);
  assert.deepEqual(readGuardValue('["a","b"]'), ['a', 'b']);
  assert.equal(readGuardValue('"3"'), '3');
  for (const typed of ['o', 'ok', 'all good', '3', '"3"', 'true', '"true"', '["a","b"]', '"o"k', '']) {
    assert.equal(guardValueText(readGuardValue(typed)), typed, `typed ${typed}`);
  }
  assert.equal(guardValueText(undefined), '');
});

test('the declared output fields of a node come from its output schema', () => {
  const [plan, gate] = designNodes({ id: 'w', nodes: [
    { id: 'plan', kind: 'agent', output: { schema: { type: 'object', properties: { score: { type: 'number' }, passed: { type: 'boolean' } } } } },
    { id: 'gate', kind: 'approval' },
  ] });
  assert.deepEqual(outputFields(plan!), ['score', 'passed']);
  assert.deepEqual(outputFields(gate!), []);
});

test('a workflowShow answer opens as its definition, version and the keys ax left out', () => {
  const shown = shownWorkflow({
    workflow: { id: 'w', name: 'W', nodes: [] }, version: 4,
    unknownKeys: [{ node: null, field: 'colour', message: 'unknown key: colour' }, { node: 'a', field: 'tint', message: 'unknown key: nodes[0].tint' }],
    problems: [{ node: 'a', field: 'agent', message: 'agent ghost does not exist' }],
  });
  assert.deepEqual(shown?.doc, { id: 'w', name: 'W', nodes: [] });
  assert.equal(shown?.version, 4);
  assert.deepEqual(shown?.unknownKeys.map((p) => p.message), ['unknown key: colour', 'unknown key: nodes[0].tint']);
  assert.deepEqual(shown?.problems.map((p) => p.message), ['agent ghost does not exist']);
  assert.equal(shownWorkflow({ nothing: true }), null);
});
