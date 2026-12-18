import { test } from 'node:test';
import assert from 'node:assert/strict';
import { defaultDiffPair, exportName, fileSize, parseArtifactPage, parseArtifactText, parseOverview, parseProposals, parseTopicView, parseTurns, shortTime, turnSummary } from './intelModel.ts';

const meta = {
  slug: 'release-plan', title: 'Release plan', kind: 'plan', topic: 'release-flow', session: 's-1',
  created: '2026-12-12T10:00:00+01:00', updated: '2026-12-12T11:00:00+01:00', latest: 2,
  versions: [{ version: 1, at: '2026-12-12T10:00:00+01:00', note: 'created', chars: 7 }, { version: 2, at: '2026-12-12T11:00:00+01:00', note: 'publish', chars: 20 }],
};

test('artifact list and get answers read', () => {
  const page = parseArtifactPage({ artifacts: [meta, { nope: 1 }], total: 3, nextOffset: 1 });
  assert.equal(page?.artifacts.length, 1);
  assert.equal(page?.artifacts[0]?.versions[1]?.note, 'publish');
  assert.equal(page?.nextOffset, 1);
  assert.equal(parseArtifactPage({}), null);
  const got = parseArtifactText({ artifact: meta, version: 1, body: '1. Tag' });
  assert.equal(got?.version, 1);
  assert.equal(got?.body, '1. Tag');
  assert.equal(parseArtifactText({ artifact: {} }), null);
  assert.deepEqual(got?.attachments, []);
  const shot = parseArtifactText({ artifact: meta, version: 2, body: 'x', attachments: [{ name: 'home.png', size: 2048, mime: 'image/png', sha256: 'ab' }, { size: 1 }] });
  assert.deepEqual(shot?.attachments, [{ name: 'home.png', size: 2048, mime: 'image/png', sha256: 'ab' }]);
  assert.equal(fileSize(900), '900 B');
  assert.equal(fileSize(2048), '2 KB');
  assert.equal(fileSize(1_572_864), '1.5 MB');
});

test('diff pair and export name', () => {
  const a = parseArtifactPage({ artifacts: [meta] })!.artifacts[0]!;
  assert.deepEqual(defaultDiffPair(a, 2), { from: 1, to: 2 });
  assert.deepEqual(defaultDiffPair(a, 1), { from: 1, to: 2 });
  assert.equal(defaultDiffPair({ ...a, latest: 1 }, 1), null);
  assert.equal(exportName('release plan', 3), 'release-plan-v3.md');
});

test('overview, topic, turns and proposals read', () => {
  const o = parseOverview({ topics: [{ topic: 'release-flow', hasNote: true, artifacts: 2, pending: 1 }, { topic: '' }], counts: { topics: 1, artifacts: 2, turns: 5, pending: 1 } });
  assert.equal(o?.topics.length, 1);
  assert.equal(o?.counts.turns, 5);
  const turn = { turnId: 't1', sessionId: 's-1', sessionName: 'Release', atMs: 1, request: 'r', summary: 'Asked: r', modelSummary: '', files: ['a.rs', 3], commits: [{ hash: 'abc', subject: 's' }] };
  const t = parseTurns({ turns: [turn], total: 1, nextOffset: null });
  assert.deepEqual(t.turns[0]?.files, ['a.rs']);
  assert.equal(turnSummary(t.turns[0]!), 'Asked: r');
  assert.equal(turnSummary({ ...t.turns[0]!, modelSummary: 'Better.' }), 'Better.');
  const v = parseTopicView({ topic: 'release-flow', note: { topic: 'release-flow', body: 'x' }, memories: [{ id: 'm1', kind: 'decision', title: 'Tag first' }], artifacts: [meta], turns: [turn], proposals: [{ id: 'p1', title: 'T', body: 'B' }] });
  assert.equal(v?.note?.body, 'x');
  assert.equal(v?.proposals[0]?.status, 'pending');
  const p = parseProposals({ proposals: [{ id: 'p1', status: 'merged', memoryId: 'm1' }, { id: '' }], total: 1 });
  assert.equal(p.proposals.length, 1);
  assert.equal(p.proposals[0]?.memoryId, 'm1');
});

test('short time', () => {
  assert.match(shortTime('2026-12-12T10:05:00+01:00'), /^2026-12-12 \d\d:05$/);
  assert.equal(shortTime(0), '');
  assert.equal(shortTime(''), '');
});
