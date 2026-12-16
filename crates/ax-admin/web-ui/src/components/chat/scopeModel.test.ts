import assert from 'node:assert/strict';
import { test } from 'node:test';
import { addScope, removeScope, scopeArgs, scopeOptions, slashAt, withoutSlash, type ScopeCatalog } from './scopeModel.ts';

const catalog: ScopeCatalog = {
  periods: [{ label: 'Today', since: '2026-12-12', until: '2026-12-12' }, { label: 'Yesterday', since: '2026-12-11', until: '2026-12-11' }, { label: 'All time', since: null, until: null }],
  agents: ['claude', 'copilot', 'cursor'],
  folders: ['/io/ax', '/io/site'],
  sessions: [{ id: 'f2b2be56', title: 'Release ax 2026.7.0' }],
};

test('type-to-filter over every kind, accents and case ignored', () => {
  assert.deepEqual(scopeOptions('yest', catalog).map((o) => o.key), ['period:Yesterday']);
  assert.deepEqual(scopeOptions('agent c', catalog).map((o) => o.scope.value), ['claude', 'copilot', 'cursor']);
  assert.deepEqual(scopeOptions('commits', catalog).map((o) => o.key), ['source:commits']);
  assert.deepEqual(scopeOptions('release', catalog).map((o) => o.key), ['session:f2b2be56']);
  assert.equal(scopeOptions('', catalog).length, 3 + 7 + 3 + 2 + 1);
  // A path offers itself as a file and as a folder.
  assert.deepEqual(scopeOptions('src/ledger.rs', catalog).map((o) => o.key), ['file:src/ledger.rs', 'folder:src/ledger.rs']);
  // What is chosen is not offered again.
  assert.deepEqual(scopeOptions('yest', catalog, [{ kind: 'period', value: 'Yesterday', label: 'Yesterday' }]), []);
});

test('one period at a time, sources add up, removing takes one away', () => {
  let s = addScope([], { kind: 'period', value: 'Today', label: 'Today', since: '2026-12-12', until: '2026-12-12' });
  s = addScope(s, { kind: 'period', value: 'Yesterday', label: 'Yesterday', since: '2026-12-11', until: '2026-12-11' });
  s = addScope(s, { kind: 'source', value: 'chats', label: 'Chats' });
  s = addScope(s, { kind: 'source', value: 'commits', label: 'Commits' });
  assert.deepEqual(s.map((x) => x.value), ['Yesterday', 'chats', 'commits']);
  assert.deepEqual(removeScope(s, { kind: 'source', value: 'chats' }).map((x) => x.value), ['Yesterday', 'commits']);
});

test('scopes become search arguments', () => {
  const r = scopeArgs([
    { kind: 'period', value: 'Yesterday', label: 'Yesterday', since: '2026-12-11', until: '2026-12-11' },
    { kind: 'agent', value: 'claude', label: 'claude' },
    { kind: 'session', value: 'f2b2be56', label: 'Release' },
    { kind: 'folder', value: '/io/ax', label: 'ax' },
    { kind: 'file', value: 'src/ledger.rs', label: 'ledger.rs' },
    { kind: 'source', value: 'commits', label: 'Commits' },
  ]);
  assert.deepEqual(r.args, { since: '2026-12-11', until: '2026-12-11', agent: 'claude', fromSession: 'f2b2be56', folder: '/io/ax' });
  assert.deepEqual(r.terms, ['src/ledger.rs']);
  assert.deepEqual(r.sources, ['commits']);
  // All time sends no dates.
  assert.deepEqual(scopeArgs([{ kind: 'period', value: 'All time', label: 'All time', since: null, until: null }]).args, {});
});

test('the slash being typed, and the text without it', () => {
  assert.deepEqual(slashAt('/yest', 5), { start: 0, query: 'yest' });
  assert.deepEqual(slashAt('wat deed ik /agent cl', 21), { start: 12, query: 'agent cl' });
  assert.equal(slashAt('src/ledger.rs', 13), null);
  assert.equal(slashAt('geen slash', 10), null);
  assert.equal(withoutSlash('wat deed ik /agent cl', { start: 12, query: 'agent cl' }), 'wat deed ik ');
  assert.equal(withoutSlash('/yest', { start: 0, query: 'yest' }), '');
});
