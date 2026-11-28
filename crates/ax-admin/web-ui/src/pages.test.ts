import assert from 'node:assert/strict';
import { test } from 'node:test';
import { ADMIN_TOOLS, MODES, NAV_GROUPS, PAGES, hasAdminAccess, hashFor, modeAllows, modeFrom, pageFromHash, routeFromHash, visibleGroups, visiblePages, visibleSections } from './pages.ts';

const CONTEXT = ['ax_preflight', 'ax_status', 'ax_search', 'ax_node', 'ax_explore', 'ax_rules', 'ax_skill', 'ax_recall', 'ax_session'];

test('a context-only server shows the pillars it has tools for and no environment pages', () => {
  const ids = visiblePages(CONTEXT).map((p) => p.id);
  assert.deepEqual(ids, ['overview', 'shared-rules', 'shared-skills', 'code-search', 'code-symbol', 'code-explore', 'memory-vault', 'memory-sessions', 'activity-stats', 'tools']);
  assert.equal(hasAdminAccess(CONTEXT), false);
  const groups = visibleGroups(visiblePages(CONTEXT)).map((g) => g.id);
  assert.deepEqual(groups, ['home', 'policy', 'code', 'reference', 'activity', 'system']);
  assert.ok(visibleSections(visiblePages(CONTEXT)).length > 0);
});

test('an admin grant adds the environment pages', () => {
  const pages = visiblePages([...CONTEXT, ...ADMIN_TOOLS]);
  for (const id of ['system-operations', 'code-files', 'activity-usage', 'activity-logs', 'policy-specs'] as const) assert.ok(pages.some((p) => p.id === id), id);
  assert.ok(visibleSections(pages).some((s) => s.id === 'environment'));
  assert.equal(hasAdminAccess([...CONTEXT, 'ax_logs']), true);
  assert.equal(hasAdminAccess([...CONTEXT, 'ax_policy_manage']), true);
});

test('one listed tool is enough for its page, and Tools is always there', () => {
  assert.deepEqual(visiblePages(['ax_callers']).map((p) => p.id), ['code-symbol', 'tools']);
  assert.deepEqual(visiblePages(['ax_remember']).map((p) => p.id), ['memory-vault', 'tools']);
  assert.deepEqual(visiblePages([]).map((p) => p.id), ['tools']);
  assert.deepEqual(visiblePages(['ax_future_tool']).map((p) => p.id), ['tools']);
});

test('the sidebar follows the Command Center: policy, code, reference, activity, system', () => {
  assert.deepEqual(NAV_GROUPS.map((g) => g.id), ['home', 'policy', 'code', 'reference', 'activity', 'system']);
  // Pages are listed group by group, so the sidebar order is the page order.
  const order = PAGES.map((p) => NAV_GROUPS.findIndex((g) => g.id === p.group));
  assert.deepEqual(order, [...order].sort((a, b) => a - b));
  // Managing rules, skills and sessions happens inside the pages that list them.
  const inside = ['ax_policy_manage', 'ax_sessions'];
  for (const tool of ADMIN_TOOLS.filter((t) => !inside.includes(t))) assert.ok(PAGES.some((p) => p.tools.includes(tool)), `${tool} has a page`);
});

test('addresses select a page and an item, and old addresses still work', () => {
  const pages = visiblePages(CONTEXT);
  assert.deepEqual(routeFromHash('#/shared/skills/startup', pages), { page: 'shared-skills', item: 'startup' });
  assert.deepEqual(routeFromHash('#/shared/skills', pages), { page: 'shared-skills', item: null });
  assert.deepEqual(routeFromHash('#/shared/rules/no%20spaces%2Fslash', pages), { page: 'shared-rules', item: 'no spaces/slash' });
  assert.equal(pageFromHash('#/skills', pages), 'shared-skills');
  assert.equal(pageFromHash('#/memory', pages), 'memory-vault');
  assert.equal(pageFromHash('#memory', pages), 'memory-vault');
  assert.equal(pageFromHash('', pages), 'overview');
  assert.equal(pageFromHash('#/activity/logs', pages), 'overview', 'a page that is not visible falls back');
  const all = visiblePages([...CONTEXT, ...ADMIN_TOOLS]);
  assert.equal(pageFromHash('#/environment/logs', all), 'activity-logs', 'addresses from before the regroup still work');
  assert.equal(pageFromHash('#/code/index', all), 'activity-stats');
  assert.equal(pageFromHash('#/operations', pages), 'overview');
  assert.equal(pageFromHash('#/nope', visiblePages([])), 'tools');
  assert.deepEqual(routeFromHash('#/shared/skills/%E0%A4%A', pages), { page: 'shared-skills', item: null }, 'a broken escape is ignored');
});

test('hashFor and routeFromHash round-trip', () => {
  const pages = visiblePages(CONTEXT);
  for (const item of [null, 'startup', 'a/b c', 'ünïcode']) {
    assert.deepEqual(routeFromHash(hashFor('shared-skills', item), pages), { page: 'shared-skills', item });
  }
});

test('modes show more as they go up, and every page is reachable in hardcore', () => {
  const all = [...CONTEXT, ...ADMIN_TOOLS, 'ax_policy_capture', 'ax_insights', 'ax_durable', 'ax_cache_status'];
  const novice = visiblePages(all, 'novice').map((p) => p.id);
  const pro = visiblePages(all, 'pro').map((p) => p.id);
  const hardcore = visiblePages(all, 'hardcore').map((p) => p.id);
  assert.ok(novice.length < pro.length && pro.length < hardcore.length);
  for (const id of novice) assert.ok(pro.includes(id), id);
  for (const id of pro) assert.ok(hardcore.includes(id), id);
  assert.deepEqual(novice, ['overview', 'shared-rules', 'shared-skills', 'policy-specs', 'code-search', 'code-explore', 'memory-vault']);
  assert.ok(!pro.includes('tools') && hardcore.includes('tools'));
  assert.equal(hardcore.length, PAGES.length);
  assert.equal(modeAllows('pro', 'novice'), true);
  assert.equal(modeAllows('novice', 'pro'), false);
  assert.equal(modeFrom('hardcore'), 'hardcore');
  assert.equal(modeFrom('nonsense'), 'pro');
  assert.deepEqual(MODES.map((m) => m.id), ['novice', 'pro', 'hardcore']);
});

test('a page the mode hides falls back to the first visible page', () => {
  const pages = visiblePages(CONTEXT, 'novice');
  assert.equal(pageFromHash('#/code/symbol', pages), 'overview');
});

test('Settings needs ax_settings and at least Pro mode', () => {
  assert.equal(visiblePages([...CONTEXT, 'ax_logs']).some((p) => p.id === 'system-settings'), false);
  assert.deepEqual(visiblePages(['ax_settings']).map((p) => p.id), ['system-settings', 'tools']);
  assert.deepEqual(visiblePages(['ax_settings'], 'pro').map((p) => p.id), ['system-settings']);
  assert.deepEqual(visiblePages(['ax_settings'], 'novice').map((p) => p.id), []);
  assert.equal(hasAdminAccess(['ax_settings']), true);
  assert.equal(hashFor('system-settings'), '#/system/settings');
  assert.equal(routeFromHash('#/system/settings', visiblePages(['ax_settings'])).page, 'system-settings');
});

test('Settings is also offered to a credential that only manages access', () => {
  assert.deepEqual(visiblePages(['ax_access'], 'pro').map((p) => p.id), ['system-settings']);
  assert.equal(PAGES.find((p) => p.id === 'system-settings')?.tools.includes('ax_access'), true);
  // ...or only the API keys of the server.
  assert.deepEqual(visiblePages(['ax_api_keys'], 'pro').map((p) => p.id), ['system-settings']);
});
