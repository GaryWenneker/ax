import test from 'node:test';
import assert from 'node:assert/strict';
import type { SharedItem } from './sharedPolicyModel.ts';
import { adoptArgs, byRoute, canAdopt, catalogFrom, conflictFor, conflictsOf, dateText, isNew, itemsOf, mappedLines, itemsText, ownerLabel, routeCounts, routeLabel, syncedText, takeVisit } from './sharedPolicyModel.ts';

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
  const [ada] = itemsOf(catalogFrom(raw), 'agent') as SharedItem[] as [SharedItem];
  assert.equal(isNew(ada, null), false);
  assert.equal(isNew(ada, 40), true);
  assert.equal(isNew(ada, 60), false);
});

test('conflicts per kind and per item', () => {
  const c = catalogFrom(raw);
  assert.equal(conflictsOf(c, 'agent').length, 1);
  const [ada, mine] = itemsOf(c, 'agent') as SharedItem[] as [SharedItem, SharedItem];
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
  const [ada] = itemsOf(catalogFrom(raw), 'agent') as SharedItem[] as [SharedItem];
  assert.deepEqual(mappedLines(ada), ['tools: read']);
});

const routed = {
  items: [
    { kind: 'rule', id: 'tabs', path: '.cursor/rules/tabs.mdc', format: 'cursor', shared: true },
    { kind: 'rule', id: 'tabs', path: 'rules/tabs.md', route: 'global', sourceId: 'team', sourceName: 'Team drive', sourceLocation: '/Volumes/Team', syncedAt: 1000, maps: true },
    { kind: 'agent', id: 'review', path: 'agents/review.md', route: 'server', sourceId: 'c1', sourceName: 'team-ax', maps: true },
    { kind: 'agent', id: 'same', path: 'agents/same.md', route: 'server', sourceId: 'c1', sourceName: 'team-ax', maps: true, sameAsLocal: true },
    { kind: 'rule', id: 'odd', path: 'x', route: 'elsewhere' },
  ],
  conflicts: [
    { kind: 'rule', id: 'tabs', reason: 'same-id', summary: 's', sides: [
      { label: 'Cursor', route: 'repo', inEffect: true, path: '.cursor/rules/tabs.mdc', body: 'a' },
      { label: 'Team drive (global)', route: 'global', inEffect: false, path: '/Volumes/Team/rules/tabs.md', body: 'b' },
    ] },
  ],
  sources: [{ id: 'team', name: 'Team drive', kind: 'folder', path: '/Volumes/Team', lastSynced: 1000, items: 1 }, { nope: true }],
};

test('items carry their route, source and sync time; unknown routes read as the repository', () => {
  const c = catalogFrom(routed);
  assert.ok(c);
  assert.equal(c.sources.length, 1);
  assert.deepEqual(c.items.map((i) => i.route), ['repo', 'global', 'server', 'server', 'repo']);
  assert.deepEqual(c.items.slice(0, 3).map(routeLabel), ['Repository', 'Global: Team drive', 'Shared by server team-ax']);
  assert.deepEqual(routeCounts(c.items), { all: 5, repo: 2, global: 1, server: 2 });
  assert.equal(byRoute(c.items, 'global').length, 1);
  assert.equal(byRoute(c.items, 'all').length, 5);
});

test('a conflict is found for the item on each side, and marks the one in effect', () => {
  const c = catalogFrom(routed)!;
  const [repo, global] = c.items as SharedItem[] as [SharedItem, SharedItem];
  const conflict = conflictFor(c.conflicts, global);
  assert.ok(conflict);
  assert.equal(conflictFor(c.conflicts, repo), conflict);
  assert.deepEqual(conflict.sides.map((s) => s.inEffect), [true, false]);
});

test('global and server items can be adopted; repository and in-use ones not', () => {
  const c = catalogFrom(routed)!;
  const [repo, global, server, same] = c.items as SharedItem[] as [SharedItem, SharedItem, SharedItem, SharedItem];
  assert.equal(canAdopt(repo), false);
  assert.equal(canAdopt(global), true);
  assert.equal(canAdopt(server), true);
  assert.equal(canAdopt(same), false);
  assert.deepEqual(adoptArgs(global, [], false), { action: 'adopt', kind: 'rule', id: 'tabs', source: 'team', path: 'rules/tabs.md' });
  const ext = [{ sourceId: 'c1', kind: 'agent', id: 'review', text: '---\nname: review\n---\nx' }];
  assert.deepEqual(adoptArgs(server, ext, true), { action: 'adopt', kind: 'agent', id: 'review', overwrite: true, text: '---\nname: review\n---\nx' });
  assert.equal(adoptArgs(server, [], false), null, 'no text without the cached server item');
});

test('sync times read as a person says them', () => {
  assert.equal(syncedText(null, 0), 'never');
  assert.equal(syncedText(1000, 20_000), 'just now');
  assert.equal(syncedText(0, 5 * 60_000), '5 min ago');
  assert.equal(syncedText(0, 3 * 3_600_000), '3 h ago');
  assert.equal(syncedText(0, 2 * 86_400_000), '2 d ago');
});

test('an item from a location or server without git history names no owner', () => {
  const c = catalogFrom(routed)!;
  assert.equal(ownerLabel(c.items[2]!), '');
  assert.equal(itemsText(1), '1 item');
  assert.equal(itemsText(3), '3 items');
});
