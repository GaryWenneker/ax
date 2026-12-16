import assert from 'node:assert/strict';
import { test } from 'node:test';
import { cacheReadShare, clientsInUse, limitTone, limitsArgs, pctLabel, planLimitsFrom, sparkline, threadTitle, quotaName, vendorName, vendorPlanName } from './planLimitsModel.ts';

const ANSWER = {
  range: '30d',
  snapshots: 3,
  current: [{ window: 'seven_day', label: 'Week', usedPercentage: 78, resetsAt: 1_797_429_600_000, capturedAt: 1_797_089_315_023, model: 'Opus', resetPassed: false }],
  history: { seven_day: [{ at: 1, usedPercentage: 95 }, { at: 2, usedPercentage: 10 }, { at: 3, usedPercentage: 78 }] },
  resets: { seven_day: [2] },
  compare: {
    from: 1_796_824_800_000, to: 1_797_089_315_023, basis: 'claude-week',
    claude: { usedPercentage: 78, resetsAt: 1_797_429_600_000, capturedAt: 1_797_089_315_023 },
    ax: { calls: 3, input: 170, output: 30, cacheRead: 1500, cacheWrite: 15, tokens: 1715, tokensWithoutCacheRead: 215 },
    statuslineSessions: 2, sessionsWithoutTranscript: 1,
  },
  threads: { total: 1700, count: 2, otherThreads: 0, otherTokens: 0, top: [
    { sessionId: 's-1', title: 'Release ax 2026.7.0', titleSource: 'claude', tokens: 1680, calls: 2, share: 0.988, lastAt: 5, project: '/w/app' },
    { sessionId: 'b1e5a6d9-7e35', title: null, tokens: 20, calls: 1, share: 0.012 },
  ] },
  statusline: { state: 'ax', command: 'ax statusline', chained: 'my.sh' },
};

test('the limits answer is read as Claude sent it', () => {
  const p = planLimitsFrom(ANSWER);
  assert.ok(p);
  assert.equal(p.windows.length, 1);
  assert.equal(p.windows[0]!.label, 'Week');
  assert.equal(p.windows[0]!.usedPercentage, 78);
  assert.deepEqual(p.windows[0]!.history.map((h) => h.usedPercentage), [95, 10, 78]);
  assert.deepEqual(p.windows[0]!.resets, [2]);
  assert.equal(p.compare?.basis, 'claude-week');
  assert.equal(p.compare?.claude?.usedPercentage, 78);
  assert.equal(p.compare?.ax.tokensWithoutCacheRead, 215);
  assert.equal(p.compare?.sessionsWithoutTranscript, 1);
  assert.equal(p.threads?.top.length, 2);
  assert.equal(threadTitle(p.threads!.top[0]!), 'Release ax 2026.7.0');
  assert.equal(threadTitle(p.threads!.top[1]!), 'Untitled session');
  assert.equal(p.statusline.state, 'ax');
  assert.equal(p.statusline.chained, 'my.sh');
});

test('an older server without the action, and an empty answer', () => {
  assert.equal(planLimitsFrom({ usage: {} }), null);
  assert.equal(planLimitsFrom(null), null);
  const empty = planLimitsFrom({ current: [], compare: { from: 1, to: 2, basis: 'last-7-days', claude: null, ax: {} } });
  assert.ok(empty);
  assert.equal(empty.windows.length, 0);
  assert.equal(empty.compare?.claude, null);
  assert.equal(empty.compare?.ax.tokens, 0);
  assert.equal(empty.threads, null);
  assert.equal(empty.statusline.state, 'unknown');
});

test('labels, tones, shares and the sparkline', () => {
  assert.equal(pctLabel(78), '78%');
  assert.equal(pctLabel(78.44), '78.4%');
  assert.equal(limitTone(50), 'ok');
  assert.equal(limitTone(78), 'warn');
  assert.equal(limitTone(100), 'danger');
  assert.equal(cacheReadShare({ calls: 1, input: 0, output: 0, cacheRead: 3, cacheWrite: 0, tokens: 4, tokensWithoutCacheRead: 1 }), 0.75);
  assert.equal(cacheReadShare({ calls: 0, input: 0, output: 0, cacheRead: 0, cacheWrite: 0, tokens: 0, tokensWithoutCacheRead: 0 }), 0);
  const s = sparkline([{ at: 0, usedPercentage: 0 }, { at: 50, usedPercentage: 100 }, { at: 200, usedPercentage: 50 }], [50, 300], 0, 100, 100, 20);
  assert.equal(s.path, 'M0,20 L50,0');
  assert.deepEqual(s.markers, [50]);
  assert.deepEqual(limitsArgs('7d'), { action: 'limits', range: '7d' });
});

test('vendor quotas and the source of a Claude reading are read', () => {
  const p = planLimitsFrom({
    current: [{ window: 'seven_day', label: 'Week', usedPercentage: 12, resetsAt: null, capturedAt: 1, model: '', resetPassed: false, sessionId: 'ax:usage-api', source: 'claude-api' }],
    vendors: [{ vendor: 'copilot', plan: 'individual_pro', capturedAt: 5, quotas: [
      { quota: 'premium_interactions', usedPercentage: 33, entitlement: 300, remaining: 201, unlimited: false, resetsAt: 9 },
      { quota: 'chat', usedPercentage: null, entitlement: 0, remaining: 0, unlimited: true, resetsAt: 9 },
    ] }],
  })!;
  assert.equal(p.windows[0]!.source, 'claude-api');
  assert.equal(p.vendors.length, 1);
  assert.equal(vendorName(p.vendors[0]!.vendor), 'GitHub Copilot');
  assert.equal(vendorPlanName(p.vendors[0]!.plan), 'Pro+');
  assert.equal(vendorPlanName('individual'), 'Individual');
  assert.equal(quotaName(p.vendors[0]!.quotas[0]!.quota), 'Premium requests');
  assert.equal(p.vendors[0]!.quotas[1]!.unlimited, true);
  assert.equal(p.vendors[0]!.quotas[1]!.usedPercentage, null);
});

test('clientsInUse names Claude only where Claude runs', () => {
  const claude = planLimitsFrom(ANSWER);
  assert.deepEqual([...clientsInUse(claude, [])], ['claude']);
  // A Copilot machine: no Claude windows or sessions, Copilot's quota and copilot sessions.
  const copilot = planLimitsFrom({ ...ANSWER, current: [], compare: null, threads: null, statusline: { state: 'not-set' }, vendors: [{ vendor: 'copilot', plan: 'pro', capturedAt: 1, quotas: [] }] });
  const seen = clientsInUse(copilot, [{ key: 'copilot', calls: 12 }, { key: 'unknown', calls: 40 }]);
  assert.ok(!seen.has('claude'));
  assert.ok(seen.has('copilot'));
  assert.equal(clientsInUse(null, [{ key: 'cursor', calls: 0 }]).size, 0, 'an agent without calls is not seen');
});
