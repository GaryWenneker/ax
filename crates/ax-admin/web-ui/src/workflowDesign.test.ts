import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  addNode, canonical, connect, designEdges, designNodes, fromSource, guardLabel, moveNode, problemsOf, related, removeEdge, removeNode,
  renameNode, setGuard, setNodeField, toSource, withLayout, workflowIdProblem, workflowSaveArgs, type WorkflowDoc,
} from './workflowDesign.ts';

const FLOW: WorkflowDoc = {
  id: 'flow',
  name: 'Flow',
  nodes: [
    { id: 'plan', kind: 'agent', agent: 'writer', prompt: 'Plan {{input}}' },
    { id: 'gate', kind: 'approval', needs: ['plan'], when: { node: 'plan', outcome: 'completed' } },
    { id: 'pause', kind: 'wait', secs: 60, needs: ['gate'] },
  ],
  layout: { plan: { x: 0, y: 0 }, gate: { x: 200, y: 0 }, pause: { x: 400, y: 0 } },
};

const ids = (doc: WorkflowDoc) => designNodes(doc).map((n) => n.id);
const needsOf = (doc: WorkflowDoc, id: string) => designNodes(doc).find((n) => n.id === id)?.needs;

test('nodes and edges are read from needs; a guarded edge carries its guard and a label', () => {
  assert.deepEqual(ids(FLOW), ['plan', 'gate', 'pause']);
  const edges = designEdges(FLOW);
  assert.deepEqual(edges.map((e) => [e.from, e.to, e.guarded]), [['plan', 'gate', true], ['gate', 'pause', false]]);
  assert.equal(edges[0]!.label, 'if plan completed');
  assert.equal(edges[1]!.label, null);
});

test('guard labels say the test in words', () => {
  assert.equal(guardLabel({ node: 'a', is: 'failed' }), 'if a failed');
  assert.equal(guardLabel({ node: 'a', field: 'status', value: 'ok' }), 'if a.status = "ok"');
  assert.equal(guardLabel({ node: 'a', field: 'score', op: 'ge', value: 3 }), 'if a.score >= 3');
  assert.equal(guardLabel({ node: 'a', field: 'tag', op: 'in', value: ['x', 'y'] }), 'if a.tag in ["x","y"]');
  assert.equal(guardLabel({ node: 'a', field: 'url' }), 'if a.url exists');
});

test('a node from the palette gets a free id, its defaults and a stored position', () => {
  const one = addNode(FLOW, 'agent', { x: 10.4, y: 20.6 });
  assert.equal(one.id, 'agent-1');
  const added = designNodes(one.doc).find((n) => n.id === 'agent-1');
  assert.deepEqual(added?.raw, { id: 'agent-1', kind: 'agent', agent: '', prompt: '' });
  assert.deepEqual((one.doc.layout as Record<string, unknown>)['agent-1'], { x: 10, y: 21 });
  const two = addNode(one.doc, 'agent', { x: 0, y: 0 });
  assert.equal(two.id, 'agent-2');
  assert.deepEqual(designNodes(addNode(FLOW, 'wait', { x: 0, y: 0 }).doc).at(-1)?.raw, { id: 'wait-1', kind: 'wait', secs: 60 });
  assert.deepEqual(designNodes(addNode(FLOW, 'approval', { x: 0, y: 0 }).doc).at(-1)?.raw, { id: 'approval-1', kind: 'approval' });
  // The input is not changed.
  assert.equal(designNodes(FLOW).length, 3);
});

test('moving a node stores its position in layout', () => {
  const moved = moveNode(FLOW, 'gate', { x: 123.7, y: -8 });
  assert.deepEqual((moved.layout as Record<string, unknown>).gate, { x: 124, y: -8 });
});

test('connecting adds to needs; a self link, a duplicate and a cycle are refused with a message', () => {
  const done = connect(FLOW, 'plan', 'pause');
  assert.ok('doc' in done);
  assert.deepEqual(needsOf(done.doc, 'pause'), ['gate', 'plan']);
  const self = connect(FLOW, 'plan', 'plan');
  assert.ok('error' in self && /itself/.test(self.error));
  const twice = connect(FLOW, 'plan', 'gate');
  assert.ok('error' in twice && /already needs/.test(twice.error));
  const cycle = connect(FLOW, 'pause', 'plan');
  assert.ok('error' in cycle && /cycle/.test(cycle.error));
});

test('removing an edge drops the need and a guard on it', () => {
  const doc = removeEdge(FLOW, 'plan', 'gate');
  const gate = designNodes(doc).find((n) => n.id === 'gate');
  assert.deepEqual(gate?.needs, []);
  assert.equal(gate?.when, null);
  assert.equal('needs' in (gate?.raw ?? {}), false);
  assert.equal('when' in (gate?.raw ?? {}), false);
});

test('removing a node drops it from needs, guards and layout', () => {
  const doc = removeNode(FLOW, 'plan');
  assert.deepEqual(ids(doc), ['gate', 'pause']);
  assert.deepEqual(needsOf(doc, 'gate'), []);
  assert.equal(designNodes(doc).find((n) => n.id === 'gate')?.when, null);
  assert.equal('plan' in (doc.layout as Record<string, unknown>), false);
});

test('renaming a node follows it into needs, guards and layout; a taken or bad id is refused', () => {
  const done = renameNode(FLOW, 'plan', 'draft');
  assert.ok('doc' in done);
  assert.deepEqual(ids(done.doc), ['draft', 'gate', 'pause']);
  assert.deepEqual(needsOf(done.doc, 'gate'), ['draft']);
  assert.equal(designNodes(done.doc).find((n) => n.id === 'gate')?.when?.node, 'draft');
  assert.deepEqual((done.doc.layout as Record<string, unknown>).draft, { x: 0, y: 0 });
  const taken = renameNode(FLOW, 'plan', 'gate');
  assert.ok('error' in taken && /taken/.test(taken.error));
  const bad = renameNode(FLOW, 'plan', 'has space');
  assert.ok('error' in bad);
});

test('renaming a node rewrites its output mappings in every prompt, and only exact ones', () => {
  const doc: WorkflowDoc = { id: 'w', name: 'W', nodes: [
    { id: 'inspect', kind: 'agent', agent: 'a', prompt: 'x', output: { schema: { type: 'object', properties: { summary: { type: 'string' } } } } },
    { id: 'inspector', kind: 'agent', agent: 'a', prompt: 'y', output: { schema: { type: 'object', properties: { summary: { type: 'string' } } } } },
    { id: 'update', kind: 'agent', agent: 'b', needs: ['inspect', 'inspector'],
      prompt: 'Found: {{nodes.inspect.output.summary}} and {{ nodes.inspect.output.summary }}; other {{nodes.inspector.output.summary}}; text nodes.inspect.output.summary; {{inputs.inspect}}' },
  ] };
  const done = renameNode(doc, 'inspect', 'look');
  assert.ok('doc' in done);
  assert.equal(designNodes(done.doc).find((n) => n.id === 'update')?.raw.prompt,
    'Found: {{nodes.look.output.summary}} and {{ nodes.look.output.summary }}; other {{nodes.inspector.output.summary}}; text nodes.inspect.output.summary; {{inputs.inspect}}');
  // The input is not changed.
  assert.match(String(designNodes(doc).find((n) => n.id === 'update')?.raw.prompt), /nodes\.inspect\.output/);
});

test('a rename onto an id with a leftover layout entry keeps the node where it was', () => {
  const doc: WorkflowDoc = { id: 'p-five', nodes: [{ id: 'a', kind: 'wait', secs: 5 }],
    layout: { a: { x: 0, y: 0 }, z: { x: 900, y: 700 } } };
  const done = renameNode(doc, 'a', 'z');
  assert.ok('doc' in done);
  assert.deepEqual(done.doc.layout, { z: { x: 0, y: 0 } });
  assert.deepEqual(ids(done.doc), ['z']);
});

test('a node field is set, and an empty value removes the key', () => {
  const doc = setNodeField(FLOW, 'plan', 'timeoutSecs', 300);
  assert.equal(designNodes(doc)[0]!.raw.timeoutSecs, 300);
  const cleared = setNodeField(doc, 'plan', 'timeoutSecs', undefined);
  assert.equal('timeoutSecs' in designNodes(cleared)[0]!.raw, false);
});

test('a guard is set on a node and removed', () => {
  const guarded = setGuard(FLOW, 'pause', { node: 'gate', field: 'ok', op: 'eq', value: true });
  assert.deepEqual(designNodes(guarded)[2]!.when, { node: 'gate', field: 'ok', op: 'eq', value: true });
  assert.equal(designNodes(setGuard(guarded, 'pause', null))[2]!.when, null);
});

test('the dependency view: ancestors and dependants of a node', () => {
  const r = related(FLOW, 'gate');
  assert.deepEqual([...r.ancestors], ['plan']);
  assert.deepEqual([...r.dependants], ['pause']);
  assert.deepEqual([...related(FLOW, 'pause').ancestors].sort(), ['gate', 'plan']);
});

test('withLayout stores every given position, rounded, and drops places of nodes that are gone', () => {
  const doc = withLayout({ ...FLOW, layout: { ghost: { x: 1, y: 1 } } }, new Map([['plan', { x: 1.2, y: 2.8 }]]));
  assert.deepEqual(doc.layout, { plan: { x: 1, y: 3 } });
});

test('canonical form: a fixed key order, so JSON and YAML of one workflow give the same form', () => {
  const messy = { layout: { b: { y: 2, x: 1 } }, nodes: [{ needs: ['a'], kind: 'approval', id: 'b' }, { prompt: 'p', agent: 'w', kind: 'agent', id: 'a' }], name: 'N', id: 'flow' };
  const form = canonical(messy);
  assert.deepEqual(Object.keys(form), ['id', 'name', 'nodes', 'layout']);
  assert.deepEqual(Object.keys((form.nodes as Record<string, unknown>[])[1]!), ['id', 'kind', 'agent', 'prompt']);
  assert.deepEqual(Object.keys((form.layout as Record<string, Record<string, unknown>>).b!), ['x', 'y']);
  const json = toSource(messy, 'json');
  const yaml = toSource(messy, 'yaml');
  assert.deepEqual(fromSource(json, 'json').value, form);
  assert.deepEqual(fromSource(yaml, 'yaml').value, form);
  assert.match(yaml, /^id: flow\n/);
});

test('YAML: comments are read past and not kept; strings that look like other values stay strings', () => {
  const read = fromSource('# a comment\nid: flow\nname: "yes"\nnodes:\n  - id: a\n    kind: wait\n    secs: 5 # five\n', 'yaml');
  assert.equal(read.error, null);
  assert.deepEqual(read.value, { id: 'flow', name: 'yes', nodes: [{ id: 'a', kind: 'wait', secs: 5 }] });
  const again = toSource(read.value!, 'yaml');
  assert.equal(again.includes('#'), false);
  assert.deepEqual(fromSource(again, 'yaml').value, read.value);
  assert.deepEqual(fromSource(toSource({ id: 'x', name: '0123', nodes: [] }, 'yaml'), 'yaml').value, { id: 'x', name: '0123', nodes: [] });
});

test('a source that does not read names the problem; one that is not an object is refused', () => {
  assert.match(fromSource('{"id": ', 'json').error ?? '', /\S/);
  assert.match(fromSource('id: [a', 'yaml').error ?? '', /line/i);
  assert.match(fromSource('- a\n- b\n', 'yaml').error ?? '', /object/);
  assert.match(fromSource('', 'json').error ?? '', /empty/);
});

test('problems: read from the validate answer, each on its node or edge', () => {
  const problems = problemsOf({ valid: false, problems: [
    { node: 'gate', field: 'when', message: 'bad guard' },
    { node: 'gate', edge: { from: 'ghost', to: 'gate' }, field: 'needs', message: 'needs ghost' },
    { field: 'id', message: 'bad id' },
    'junk',
  ] });
  assert.equal(problems.length, 3);
  assert.deepEqual(problems[1], { node: 'gate', edge: { from: 'ghost', to: 'gate' }, field: 'needs', message: 'needs ghost' });
  assert.deepEqual(problems[2], { node: null, edge: null, field: 'id', message: 'bad id' });
  assert.deepEqual(problemsOf({ valid: true }), []);
});

// Review round 5, A1: an edit of a stored workflow keeps its id. A changed id holds Save with its
// reason, and the save names the stored id so the server refuses a body with another one.
test('an edit of a stored workflow whose id changed is held with its reason', () => {
  assert.equal(workflowIdProblem(null, 'anything'), null);
  assert.equal(workflowIdProblem('wa', 'wa'), null);
  const said = workflowIdProblem('wa', 'wb');
  assert.ok(said !== null && said.includes('wa') && said.includes('wb') && /new workflow/i.test(said), String(said));
  assert.ok(workflowIdProblem('wa', '') !== null);
  assert.ok(workflowIdProblem('wa', undefined) !== null);
});

test('a save of an edit names the stored id; a new workflow is created', () => {
  const doc: WorkflowDoc = { id: 'wa', name: 'A', nodes: [] };
  assert.deepEqual(workflowSaveArgs(doc, 'wa', 3), { action: 'workflowSave', body: doc, basedOn: 3, id: 'wa' });
  assert.deepEqual(workflowSaveArgs(doc, null, null), { action: 'workflowSave', body: doc, create: true });
});
