import assert from 'node:assert/strict';
import { test } from 'node:test';
import { periodRows, prGroups, prsOf, shapeAsk, sortRows, treeOf } from './answerViews.ts';
import { remoteToWeb } from './refLinks.ts';
import type { HistoryDay } from './historyModel.ts';

const days: HistoryDay[] = [{
  day: '2026-12-11', requests: 3,
  chats: [
    { project: '/io', session: 's1', title: 'Round invoice totals', agent: 'claude', sourceDir: '/io/alpha', turns: [{ atMs: 2000, turn: 't2', request: 'and the ledger too', answer: 'done' }, { atMs: 1000, turn: 't1', request: 'Round invoice totals', answer: null }] },
    // A chat with nothing but its session: no title, agent or folder, no turns.
    { project: '', session: 's2', title: null, agent: null, sourceDir: null, turns: [] },
  ],
  commits: [
    { atMs: 3000, hash: 'aaaaaaa1', subject: 'Merge pull request #43 from acme/cents', folder: '/io/alpha', remote: 'git@github.com:acme/ledger.git' },
    { atMs: 2500, hash: 'bbbbbbb2', subject: 'Ledger: never floats (#42)', folder: '/io/alpha', remote: 'git@github.com:acme/ledger.git' },
    // No remote: no links, nothing guessed.
    { atMs: 500, hash: 'ccccccc3', subject: 'Local work (#7)', folder: null, remote: null },
  ],
}];

test('rows come only from ax data; missing fields stay null', () => {
  const rows = periodRows(days);
  assert.deepEqual(rows.map((r) => r.id.split('|')[0] + ':' + r.atMs), ['commit:3000', 'commit:2500', 'chat:2000', 'commit:500', 'chat:0']);
  const chat = rows.find((r) => r.kind === 'chat' && r.session === 's1')!;
  assert.equal(chat.kind === 'chat' && chat.subtitle, 'and the ledger too');
  assert.equal(chat.kind === 'chat' && chat.firstMs, 1000);
  const bare = rows.find((r) => r.kind === 'chat' && r.session === 's2')!;
  assert.deepEqual(bare.kind === 'chat' && [bare.title, bare.agent, bare.folder, bare.subtitle], ['s2', null, null, null]);
  const local = rows.find((r) => r.kind === 'commit' && r.hash === 'ccccccc3')!;
  assert.equal(local.kind === 'commit' && local.repo, null);
  // Without a forge, "(#7)" is not known to be a pull request: no chip, no state.
  assert.deepEqual(local.kind === 'commit' && local.prs, []);
});

test('a merge commit says its pull request is merged; a squash subject leaves the state unknown', () => {
  const repo = remoteToWeb('git@github.com:acme/ledger.git');
  assert.deepEqual(prsOf('Merge pull request #43 from acme/cents', repo), [{ n: 43, url: 'https://github.com/acme/ledger/pull/43', state: 'merged' }]);
  assert.deepEqual(prsOf('Ledger: never floats (#42)', repo), [{ n: 42, url: 'https://github.com/acme/ledger/pull/42', state: null }]);
  assert.deepEqual(prsOf('No reference here', repo), []);
  const groups = prGroups(periodRows(days));
  assert.deepEqual(groups.merged.map((p) => p.n), [43]);
  assert.deepEqual(groups.other.map((p) => p.n), [42]);
});

test('sort, tree and the presentation a follow-up asks for', () => {
  const rows = periodRows(days);
  assert.deepEqual(sortRows(rows, 'when', false).map((r) => r.atMs), [0, 500, 2000, 2500, 3000]);
  assert.equal(sortRows(rows, 'what', false)[0]!.kind, 'commit');
  assert.deepEqual(treeOf(rows).map((d) => [d.day, d.chats.length, d.commits.length]), [['2026-12-11', 2, 3]]);
  assert.equal(shapeAsk('zet het in een tabel'), 'table');
  assert.equal(shapeAsk('kan je het als boom laten zien?'), 'tree');
  assert.equal(shapeAsk('als lijstje graag'), 'list');
  assert.equal(shapeAsk('waarom faalde de build?'), null);
});
