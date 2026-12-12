import test from 'node:test';
import assert from 'node:assert/strict';
import { catalogFrom, conflictFor, conflictsOf, dateText, isNew, itemsOf, mappedLines, ownerLabel, takeVisit } from './sharedPolicyModel.ts';

const raw = {
  head: 'abc',
  items: [
    { kind: 'agent', id: 'reviewer', path: '.github/agents/reviewer.agent.md', format: 'copilot', formatLabel: 'GitHub Copilot', shared: true, byColleague: true, author: 'Ada', date: '2026-12-10T10:00:00+01:00', commit: '1234567890', changedAt: 50, maps: true, mapped: { model: null, tools: ['read'] } },
    { kind: 'agent', id: 'mine', path: '.claude/agents/mine.md', format: 'claude', shared: true, byColleague: false, author: 'Gary', date: '2026-12-11T10:00:00+01:00', changedAt: 10 },
    { kind: 'agent', id: 'scratch', path: '.claude/agents/scratch.md', format: 'claude', shared: false, changedAt: 10 },
    { kind: 'rule', id: 'style', path: '.cursor/rules/style.mdc', format: 'cursor', shared: true },
    { kind: 'bogus', id: 'x', path: 'x' },
  ],
  conflicts: [
    { kind: 'agent', id: 'reviewer', reason: 'same-id', summary: 's', sides: [{ label: 'a', path: '.github/agents/reviewer.agent.md', body: 'x' }, { label: 'b', path: '.claude/agents/reviewer.md', body: 'y' }] },
    { kind: 'rule', id: 'style', reason: 'overrides-local', summary: 's', sides: [] },
  ],
};

test('catalogFrom keeps valid items and refuses an older answer', () => {
  const c = catalogFrom(raw);
  assert.ok(c);
  assert.equal(c.items.length, 4);
  assert.equal(catalogFrom({ text: 'Policy indexed' }), null);
});

test('colleagues come first, and the owner chip says who', () => {
  const c = catalogFrom(raw);
  const agents = itemsOf(c, 'agent');
  assert.deepEqual(agents.map((a) => a.id), ['reviewer', 'mine', 'scratch']);
  assert.deepEqual(agents.map(ownerLabel), ['Shared by Ada', 'Shared by you', 'Personal, not committed']);
});

test('new since the last visit only after a first visit', () => {
  const [ada] = itemsOf(catalogFrom(raw), 'agent');
  assert.equal(isNew(ada, null), false);
  assert.equal(isNew(ada, 40), true);
  assert.equal(isNew(ada, 60), false);
});

test('conflicts per kind and per item', () => {
  const c = catalogFrom(raw);
  assert.equal(conflictsOf(c, 'agent').length, 1);
  const [ada, mine] = itemsOf(c, 'agent');
  assert.equal(conflictFor(conflictsOf(c, 'agent'), ada)?.reason, 'same-id');
  assert.equal(conflictFor(conflictsOf(c, 'agent'), mine), null);
});

test('takeVisit returns the previous visit and stores this one', () => {
  const map = new Map<string, string>();
  const store = { getItem: (k: string) => map.get(k) ?? null, setItem: (k: string, v: string) => { map.set(k, v); } };
  assert.equal(takeVisit(store, 'k', 100), null);
  assert.equal(takeVisit(store, 'k', 200), 100);
  assert.equal(takeVisit(null, 'k', 300), null);
});

test('dates are English and mapped lines skip empty values', () => {
  assert.match(dateText('2026-12-10T10:00:00+01:00'), /Dec 10, 2026/);
  assert.equal(dateText(null), '');
  const [ada] = itemsOf(catalogFrom(raw), 'agent');
  assert.deepEqual(mappedLines(ada), ['tools: read']);
});
