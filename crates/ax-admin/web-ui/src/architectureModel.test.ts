import assert from 'node:assert/strict';
import { test } from 'node:test';
import { buildMap, communityNodeId, communityOf, godNodeId, insightsFrom, neighbourhood, reportFrom } from './architectureModel.ts';

const RAW = {
  nodeCount: 1200,
  edgeCount: 5400,
  numCommunities: 3,
  modularity: 0.61,
  godNodes: [
    { nodeId: 'n1', name: 'run', qualifiedName: 'ax_core::Ax::run', filePath: 'core.rs', kind: 'method', inDegree: 40, outDegree: 10, degree: 50 },
    { nodeId: 'n2', name: 'parse', qualifiedName: 'cfg::parse', filePath: 'cfg.rs', kind: 'function', inDegree: 30, outDegree: 2, degree: 32 },
    { nodeId: 'n3', name: 'lonely', qualifiedName: 'x::lonely', filePath: 'x.rs', kind: 'function', inDegree: 1, outDegree: 1, degree: 2 },
    { bogus: true },
  ],
  communities: [
    { communityId: 2, label: 'config', size: 40, keyNodes: ['cfg::parse', 'cfg::load'] },
    { communityId: 1, label: 'core', size: 300, keyNodes: ['run', 'Ax'] },
    { communityId: 3, label: 'web', size: 12, keyNodes: [] },
    { label: 'no id' },
  ],
  surprisingConnections: [
    { sourceId: 'a', targetId: 'b', sourceName: 'a', targetName: 'b', kind: 'calls', confidence: 'extracted', sourceCommunity: 1, targetCommunity: 2, sourceModule: 'core', targetModule: 'cfg', score: 0.4 },
    { sourceId: 'c', targetId: 'd', sourceName: 'c', targetName: 'd', kind: 'calls', confidence: 'inferred', sourceCommunity: 2, targetCommunity: 1, sourceModule: 'cfg', targetModule: 'core', score: 0.9 },
    { sourceId: 'n3', targetId: 'e', sourceName: 'lonely', targetName: 'e', kind: 'references', confidence: 'ambiguous', sourceCommunity: 3, targetCommunity: 1, sourceModule: 'x', targetModule: 'core', score: 0.2 },
    { sourceId: 'z', targetId: 'z2', sourceCommunity: 1, targetCommunity: 99, score: 1 },
  ],
  suggestedQuestions: ['How does `run` connect?', 7],
};

test('insights are read defensively and sorted', () => {
  const ins = insightsFrom(RAW, '');
  assert.ok(ins);
  assert.deepEqual(ins.communities.map((c) => c.label), ['core', 'config', 'web']);
  assert.deepEqual(ins.godNodes.map((g) => g.name), ['run', 'parse', 'lonely']);
  assert.equal(ins.surprising[0]?.score, 1);
  assert.equal(ins.modularity, 0.61);
  assert.deepEqual(ins.questions, ['How does `run` connect?']);
  assert.equal(insightsFrom({}, 'not json'), null);
});

test('insights fall back to the JSON text, also with a cache footer', () => {
  const ins = insightsFrom({ contextCacheId: 'cc_00000000' }, `${JSON.stringify(RAW)}\n[ax context cache] tool=ax_insights id=cc_00000000`);
  assert.equal(ins?.communities.length, 3);
  assert.equal(insightsFrom(null, '{"text":"x"}'), null);
});

test('the report is the Markdown text', () => {
  assert.deepEqual(reportFrom({ markdown: '# A' }, 'ignored'), { markdown: '# A', truncated: false });
  assert.deepEqual(reportFrom({}, '# B\n[ax context cache] tool=ax_report id=cc_00000000'), { markdown: '# B', truncated: true });
});

test('god nodes find their community', () => {
  const ins = insightsFrom(RAW, '');
  assert.ok(ins);
  const [run, parse, lonely] = ins.godNodes;
  assert.ok(run && parse && lonely);
  assert.equal(communityOf(run, ins.communities, ins.surprising), 1);
  assert.equal(communityOf(parse, ins.communities, ins.surprising), 2, 'by qualified name');
  assert.equal(communityOf(lonely, ins.communities, ins.surprising), 3, 'by a surprising link');
});

test('the map folds surprising links per pair and links god nodes to communities', () => {
  const ins = insightsFrom(RAW, '');
  assert.ok(ins);
  const map = buildMap(ins);
  assert.equal(map.nodes.filter((n) => n.kind === 'community').length, 3);
  assert.equal(map.nodes.filter((n) => n.kind === 'god').length, 3);
  const pair = map.links.find((l) => l.id === 's:1-2');
  assert.equal(pair?.links.length, 2);
  assert.equal(pair?.score, 0.9);
  assert.equal(map.links.some((l) => l.target === communityNodeId(99)), false, 'links to an unknown community are left out');
  const core = map.nodes.find((n) => n.id === communityNodeId(1));
  const web = map.nodes.find((n) => n.id === communityNodeId(3));
  assert.ok(core && web && core.r > web.r);
  const near = neighbourhood(map, godNodeId('n1'));
  assert.ok(near?.has(communityNodeId(1)));
  assert.equal(neighbourhood(map, 's:1-2')?.size, 3);
  assert.equal(neighbourhood(map, null), null);
});

test('large graphs keep the biggest communities and those links need', () => {
  const communities = Array.from({ length: 60 }, (_, i) => ({ communityId: i, label: `c${i}`, size: 100 - i, keyNodes: [] }));
  const ins = insightsFrom({ communities, godNodes: [], surprisingConnections: [{ sourceCommunity: 0, targetCommunity: 59, score: 1 }] }, '');
  assert.ok(ins);
  const map = buildMap(ins, { maxCommunities: 10 });
  assert.equal(map.nodes.length, 11);
  assert.ok(map.nodes.some((n) => n.id === communityNodeId(59)));
  assert.equal(map.hiddenCommunities, 49);
});
