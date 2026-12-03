import { test } from 'node:test';
import assert from 'node:assert/strict';
import { KIND_SHAPES, shapeFor, shapeSvgPath, type NodeShape } from './nodeShapes.ts';

// Every NodeKind in crates/ax-types plus the Domain view's own kinds.
const KINDS = [
  'file', 'module', 'class', 'struct', 'interface', 'trait', 'protocol', 'function', 'method',
  'property', 'field', 'variable', 'constant', 'enum', 'enum_member', 'type_alias', 'namespace',
  'parameter', 'import', 'export', 'route', 'component', 'test', 'table', 'doc',
  'domain', 'flow', 'step',
];

test('every node kind has a shape of its own', () => {
  const seen = new Map<NodeShape, string>();
  for (const kind of KINDS) {
    assert.ok(KIND_SHAPES[kind], `${kind} has no shape`);
    const shape = shapeFor(kind);
    assert.equal(seen.get(shape), undefined, `${kind} shares ${shape} with ${seen.get(shape)}`);
    seen.set(shape, kind);
  }
});

test('unknown kinds fall back to a circle', () => {
  assert.equal(shapeFor('something_new'), 'circle');
});

test('every shape yields a closed SVG path', () => {
  for (const kind of KINDS) {
    const d = shapeSvgPath(shapeFor(kind), 0, 0, 4.5);
    assert.match(d, /^M/, kind);
    assert.doesNotMatch(d, /NaN/, kind);
  }
});
