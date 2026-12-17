import assert from 'node:assert/strict';
import { test } from 'node:test';
import { MODES, NAV_GROUPS, PAGES, firstRowAddress, hasAdminAccess, hashFor, modeAllows, modeFrom, pageFromHash, routeFromHash, visibleGroups, visiblePages, visibleSections } from './pages.ts';

/** Tools a remote server lists only with an admin grant (a fixture; the UI itself asks the server). */
const MANAGEMENT_TOOLS = [
  'ax_sync', 'ax_index', 'ax_policy_index', 'ax_files',
  'ax_cost', 'ax_tool_economics', 'ax_budget', 'ax_optimization_advice', 'ax_logs',
  'ax_policy_manage', 'ax_sessions', 'ax_specs', 'ax_settings', 'ax_offline',
];
const tool = (name: string, admin = false) => ({ name, admin });

const CONTEXT = ['ax_preflight', 'ax_status', 'ax_search', 'ax_node', 'ax_explore', 'ax_rules', 'ax_skill', 'ax_recall', 'ax_session'];

test('a context-only server shows the pillars it has tools for and no environment pages', () => {
  const ids = visiblePages(CONTEXT).map((p) => p.id);
  assert.deepEqual(ids, ['overview', 'shared-rules', 'shared-skills', 'code-search', 'code-symbol', 'code-explore', 'memory-vault', 'memory-sessions', 'activity-stats', 'system-environments', 'tools']);
  assert.equal(hasAdminAccess(CONTEXT.map((name) => tool(name))), false);
  const groups = visibleGroups(visiblePages(CONTEXT)).map((g) => g.id);
  assert.deepEqual(groups, ['home', 'policy', 'code', 'reference', 'activity', 'system']);
  assert.ok(visibleSections(visiblePages(CONTEXT)).length > 0);
});

test('an admin grant adds the environment pages', () => {
  const pages = visiblePages([...CONTEXT, ...MANAGEMENT_TOOLS]);
  for (const id of ['system-operations', 'system-offline', 'code-files', 'activity-usage', 'activity-logs', 'policy-specs'] as const) assert.ok(pages.some((p) => p.id === id), id);
  assert.ok(visibleSections(pages).some((s) => s.id === 'environment'));
});

test('admin access follows what the server says about its tools, not their names', () => {
  // A tool this version has never heard of, marked as admin by the server.
  assert.equal(hasAdminAccess([tool('ax_status'), tool('ax_compact', true)]), true);
  // A management tool name the server does not mark as admin.
  assert.equal(hasAdminAccess([tool('ax_status'), tool('ax_logs')]), false);
  assert.equal(hasAdminAccess([]), false);
});

test('one listed tool is enough for its page, and Tools is always there', () => {
  assert.deepEqual(visiblePages(['ax_callers']).map((p) => p.id), ['code-symbol', 'system-environments', 'tools']);
  assert.deepEqual(visiblePages(['ax_remember']).map((p) => p.id), ['memory-vault', 'system-environments', 'tools']);
  assert.deepEqual(visiblePages([]).map((p) => p.id), ['system-environments', 'tools']);
  assert.deepEqual(visiblePages(['ax_future_tool']).map((p) => p.id), ['system-environments', 'tools']);
});

test('the sidebar follows the Command Center: policy, agents, code, reference, activity, intelligence, learned memory, system', () => {
  assert.deepEqual(NAV_GROUPS.map((g) => g.id), ['home', 'policy', 'agents', 'code', 'reference', 'activity', 'intelligence', 'learned', 'system']);
  // Pages are listed group by group, so the sidebar order is the page order.
  const order = PAGES.map((p) => NAV_GROUPS.findIndex((g) => g.id === p.group));
  assert.deepEqual(order, [...order].sort((a, b) => a - b));
  // Managing rules, skills and sessions happens inside the pages that list them.
  const inside = ['ax_policy_manage', 'ax_sessions'];
  for (const name of MANAGEMENT_TOOLS.filter((t) => !inside.includes(t))) assert.ok(PAGES.some((p) => p.tools.includes(name)), `${name} has a page`);
});

test('every management tool belongs to one page at most', () => {
  // The call log feeds two read-only views of the same log: every call, and the preflight calls scored.
  const shared: Record<string, readonly string[]> = { ax_logs: ['activity-logs', 'activity-preflight'] };
  for (const name of MANAGEMENT_TOOLS) {
    const owners = PAGES.filter((p) => p.tools.includes(name)).map((p) => p.id);
    if (shared[name]) assert.deepEqual(owners, shared[name], name);
    else assert.ok(owners.length <= 1, name);
  }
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
  const all = visiblePages([...CONTEXT, ...MANAGEMENT_TOOLS]);
  assert.equal(pageFromHash('#/environment/logs', all), 'activity-logs', 'addresses from before the regroup still work');
  assert.equal(pageFromHash('#/code/index', all), 'activity-stats');
  assert.equal(pageFromHash('#/operations', pages), 'overview');
  assert.equal(pageFromHash('#/nope', visiblePages([])), 'system-environments');
  assert.deepEqual(routeFromHash('#/shared/skills/%E0%A4%A', pages), { page: 'shared-skills', item: null }, 'a broken escape is ignored');
});

test('hashFor and routeFromHash round-trip', () => {
  const pages = visiblePages(CONTEXT);
  for (const item of [null, 'startup', 'a/b c', 'ünïcode']) {
    assert.deepEqual(routeFromHash(hashFor('shared-skills', item), pages), { page: 'shared-skills', item });
  }
});

test('modes show more as they go up, and every page is reachable in hardcore', () => {
  const all = [...CONTEXT, ...MANAGEMENT_TOOLS, 'ax_policy_capture', 'ax_insights', 'ax_durable', 'ax_cache_status', 'ax_orchestration', 'ax_history', 'ax_project_memory', 'ax_intel', 'ax_artifact', 'ax_intelligence', 'ax_learned_memory', 'ax_admin'];
  const novice = visiblePages(all, 'novice').map((p) => p.id);
  // Every page, the optional modules' pages included, is reachable with the modules on.
  const on = { orchestration: true, learnedMemory: true, governance: true } as const;
  const pro = visiblePages(all, 'pro', on).map((p) => p.id);
  const hardcore = visiblePages(all, 'hardcore', on).map((p) => p.id);
  assert.ok(novice.length < pro.length && pro.length < hardcore.length);
  for (const id of novice) assert.ok(pro.includes(id), id);
  for (const id of pro) assert.ok(hardcore.includes(id), id);
  assert.deepEqual(novice, ['overview', 'shared-rules', 'shared-skills', 'policy-specs', 'code-search', 'code-explore', 'memory-vault', 'memory-history', 'memory-notes', 'system-environments']);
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
  assert.deepEqual(visiblePages(['ax_settings']).map((p) => p.id), ['system-settings', 'system-environments', 'tools']);
  assert.deepEqual(visiblePages(['ax_settings'], 'pro').map((p) => p.id), ['system-settings', 'system-environments']);
  assert.deepEqual(visiblePages(['ax_settings'], 'novice').map((p) => p.id), ['system-environments']);
  assert.equal(hasAdminAccess([tool('ax_settings', true)]), true);
  assert.equal(hashFor('system-settings'), '#/system/settings');
  assert.equal(routeFromHash('#/system/settings', visiblePages(['ax_settings'])).page, 'system-settings');
});

test('Settings is also offered to a credential that only manages access', () => {
  assert.deepEqual(visiblePages(['ax_access'], 'pro').map((p) => p.id), ['system-settings', 'system-environments']);
  assert.equal(PAGES.find((p) => p.id === 'system-settings')?.tools.includes('ax_access'), true);
  // ...or only the API keys of the server.
  assert.deepEqual(visiblePages(['ax_api_keys'], 'pro').map((p) => p.id), ['system-settings', 'system-environments']);
  // ...or only the global rules and skills, as an appointed manager's token does.
  assert.deepEqual(visiblePages(['ax_global_policy'], 'pro').map((p) => p.id), ['system-settings', 'system-environments']);
});

test('the navigation has Agents after Skills, in the Policy group', () => {
  const policy = PAGES.filter((p) => p.group === 'policy').map((p) => p.id);
  assert.equal(policy.indexOf('shared-agents'), policy.indexOf('shared-skills') + 1);
  // A server that offers ax_agents shows it; one that offers neither tool does not.
  assert.ok(visiblePages(['ax_agents']).some((p) => p.id === 'shared-agents'));
  assert.ok(!visiblePages(CONTEXT).some((p) => p.id === 'shared-agents'));
  // An admin of an older server keeps the page, which then says what it needs.
  assert.ok(visiblePages(['ax_policy_manage']).some((p) => p.id === 'shared-agents'));
  assert.ok(!visiblePages(['ax_agents'], 'novice').some((p) => p.id === 'shared-agents'));
  assert.deepEqual(routeFromHash('#/shared/agents/spec-validator', visiblePages(['ax_agents'])), { page: 'shared-agents', item: 'spec-validator' });
});

test('the agent pages need ax_orchestration, the module on, and at least Pro mode', () => {
  const ids = ['agent-overview', 'agent-schedules', 'agent-workflows', 'agent-runs', 'agent-events', 'agent-workers', 'agent-vendors', 'agent-budgets', 'agent-audit'];
  const on = { orchestration: true } as const;
  const shown = visiblePages(['ax_status', 'ax_orchestration'], 'pro', on).map((p) => p.id);
  for (const id of ids) assert.ok(shown.includes(id as never), id);
  assert.ok(!visiblePages(['ax_status'], 'hardcore', on).some((p) => ids.includes(p.id)));
  assert.ok(!visiblePages(['ax_status', 'ax_orchestration'], 'novice', on).some((p) => ids.includes(p.id)));
});

test('while the orchestration module is off or unknown its whole navigation and its routes are gone', () => {
  const ids = ['agent-overview', 'agent-schedules', 'agent-workflows', 'agent-runs', 'agent-events', 'agent-workers', 'agent-vendors', 'agent-budgets', 'agent-audit'];
  const tools = ['ax_status', 'ax_orchestration', 'ax_agents', 'ax_settings'];
  for (const modules of [{}, { orchestration: false }]) {
    const pages = visiblePages(tools, 'hardcore', modules);
    assert.ok(!pages.some((p) => ids.includes(p.id)), JSON.stringify(modules));
    // The sidebar group goes with them.
    assert.ok(!visibleGroups(pages).some((g) => g.id === 'agents'));
    // A direct address of a hidden page opens the first page instead.
    for (const hash of ['#/agents/runs', '#/agents/runs/abc123', '#/agents/vendors', '#/agents/overview', '#/agents/events', '#/agents/budgets', '#/agents/audit']) {
      assert.equal(routeFromHash(hash, pages).page, 'overview', hash);
    }
    // The policy Agents page (definitions) is no part of the module and stays.
    assert.ok(pages.some((p) => p.id === 'shared-agents'));
    // Settings, where the module is switched on, stays.
    assert.ok(pages.some((p) => p.id === 'system-settings'));
  }
  const on = visiblePages(tools, 'hardcore', { orchestration: true });
  assert.deepEqual(routeFromHash('#/agents/runs/abc123', on), { page: 'agent-runs', item: 'abc123' });
  assert.ok(visibleGroups(on).some((g) => g.id === 'agents'));
  // Every module page names its module; no other page does.
  for (const page of PAGES) assert.equal(page.module === 'orchestration', ids.includes(page.id), page.id);
});

test('SPEC-07 U5: the Orchestration group has Overview, Schedules, Workflows, Runs, Events, Workers, Vendors, Budgets and Audit trail', () => {
  assert.equal(NAV_GROUPS.find((g) => g.id === 'agents')?.label, 'Orchestration');
  const tools = ['ax_status', 'ax_orchestration'];
  const group = visiblePages(tools, 'pro', { orchestration: true }).filter((p) => p.group === 'agents');
  assert.deepEqual(group.map((p) => p.label),
    ['Overview', 'Schedules', 'Workflows', 'Runs', 'Events', 'Workers', 'Vendors', 'Budgets', 'Audit trail']);
  assert.deepEqual(routeFromHash('#/agents/audit', visiblePages(tools, 'pro', { orchestration: true })), { page: 'agent-audit', item: null });
  // Off: none of them.
  assert.equal(visiblePages(tools, 'pro', {}).filter((p) => p.group === 'agents').length, 0);
});

test('SPEC-07 U5/U6, AOO-07-02: one Agents route, under Policy; the old orchestration address leads there', () => {
  const tools = ['ax_status', 'ax_orchestration', 'ax_agents', 'ax_policy_manage'];
  const on = visiblePages(tools, 'hardcore', { orchestration: true });
  const agents = on.filter((p) => p.label === 'Agents');
  assert.deepEqual(agents.map((p) => [p.id, p.group, p.path]), [['shared-agents', 'policy', '/shared/agents']]);
  assert.ok(!PAGES.some((p) => p.path === '/agents/list'));
  assert.deepEqual(routeFromHash('#/agents/list', on), { page: 'shared-agents', item: null });
  // With the module off it still leads to the Policy page, which does not need the module.
  assert.deepEqual(routeFromHash('#/agents/list', visiblePages(tools, 'hardcore', {})), { page: 'shared-agents', item: null });
});

test('a page that opens its first row after the user has left it does not take the address back (D1)', () => {
  const pages = visiblePages(CONTEXT);
  // The user went from Rules to Skills; the change of page is still pending, so Rules is still rendered and its list loads.
  assert.equal(firstRowAddress('#/shared/skills', 'shared-rules', 'author-skill-rule', pages), null);
  // Rules is still the address: its first row replaces it.
  assert.equal(firstRowAddress('#/shared/rules', 'shared-rules', 'author-skill-rule', pages), '#/shared/rules/author-skill-rule');
  // An arrival on Skills may open the first skill even before React has rendered Skills.
  assert.equal(firstRowAddress('#/shared/skills', 'shared-skills', 'startup', pages), '#/shared/skills/startup');
  // The address already names that row: nothing to write.
  assert.equal(firstRowAddress('#/shared/rules/author-skill-rule', 'shared-rules', 'author-skill-rule', pages), null);
  // Another row of the same page is open in the address: a page-level replace still applies to its own page.
  assert.equal(firstRowAddress('#/shared/rules/other', 'shared-rules', null, pages), '#/shared/rules');
});

test('G.1: Offline & recovery is a System page of the memory pillar, for an admin in Pro mode', () => {
  assert.deepEqual(visiblePages(['ax_offline'], 'pro').map((p) => p.id), ['system-offline', 'system-environments']);
  assert.deepEqual(visiblePages(['ax_offline'], 'novice').map((p) => p.id), ['system-environments']);
  assert.equal(visiblePages(CONTEXT, 'hardcore').some((p) => p.id === 'system-offline'), false);
  const page = PAGES.find((p) => p.id === 'system-offline');
  assert.equal(page?.group, 'system');
  assert.equal(page?.section, 'memory');
  assert.equal(hashFor('system-offline'), '#/system/offline');
  assert.equal(routeFromHash('#/system/offline', visiblePages(['ax_offline'])).page, 'system-offline');
});

test('the Intelligence section is one group of seventeen pages, shown only when the server lists its tool', () => {
  const ids = PAGES.filter((p) => p.group === 'intelligence').map((p) => p.id);
  assert.equal(ids.length, 17);
  assert.deepEqual(ids.slice(0, 3), ['intelligence-overview', 'intelligence-providers', 'intelligence-models']);
  assert.ok(PAGES.filter((p) => p.group === 'intelligence').every((p) => p.path.startsWith('/intelligence/') && p.tools.length === 1 && p.tools[0] === 'ax_intelligence' && p.section === 'intelligence'));
  const without = visiblePages(['ax_status', 'ax_search'], 'hardcore');
  assert.ok(!without.some((p) => p.group === 'intelligence'), 'a server without the tool shows none of them');
  assert.ok(!visibleGroups(without).some((g) => g.id === 'intelligence'));
  const withTool = visiblePages(['ax_status', 'ax_intelligence'], 'pro');
  assert.equal(withTool.filter((p) => p.group === 'intelligence').length, 17);
  assert.ok(!visiblePages(['ax_intelligence'], 'novice').some((p) => p.group === 'intelligence'), 'not in the novice mode');
  assert.equal(routeFromHash('#/intelligence/budgets', withTool).page, 'intelligence-budgets');
  assert.equal(hashFor('intelligence-proposals'), '#/intelligence/proposals');
});

const LEARNED_MODULE_PAGES = ['learned-knowledge', 'learned-conflicts', 'learned-datasets', 'learned-training', 'learned-evaluations'];

test('learned pages hidden while the module is off', () => {
  const tools = ['ax_status', 'ax_settings', 'ax_learned_memory'];
  for (const modules of [{}, { learnedMemory: false }, { orchestration: true }]) {
    const pages = visiblePages(tools, 'hardcore', modules);
    assert.ok(!pages.some((p) => LEARNED_MODULE_PAGES.includes(p.id)), JSON.stringify(modules));
    // A direct address of a hidden page opens the first page instead.
    for (const hash of ['#/learned/knowledge', '#/learned/knowledge/rec-1', '#/learned/conflicts', '#/learned/datasets', '#/learned/training', '#/learned/evaluations']) {
      assert.equal(routeFromHash(hash, pages).page, 'overview', hash);
    }
  }
  const on = visiblePages(tools, 'pro', { learnedMemory: true });
  assert.deepEqual(on.filter((p) => p.group === 'learned').map((p) => p.label), ['Overview', 'Knowledge', 'Conflicts', 'Datasets', 'Training', 'Evaluations']);
  assert.deepEqual(routeFromHash('#/learned/knowledge/rec-1', on), { page: 'learned-knowledge', item: 'rec-1' });
  // On, but a server without the tool: none of them.
  assert.equal(visiblePages(['ax_status', 'ax_settings'], 'hardcore', { learnedMemory: true }).filter((p) => p.group === 'learned').length, 0);
  // Not in the novice mode.
  assert.equal(visiblePages(tools, 'novice', { learnedMemory: true }).filter((p) => p.group === 'learned').length, 0);
  // Every page of the module names it; no other page does.
  for (const page of PAGES) assert.equal(page.module === 'learnedMemory', LEARNED_MODULE_PAGES.includes(page.id), page.id);
  assert.ok(PAGES.filter((p) => p.group === 'learned').every((p) => p.path.startsWith('/learned/') && p.tools.length === 1 && p.tools[0] === 'ax_learned_memory'));
});

test('learned overview visible to a reader while off', () => {
  // A reader: no admin tools, only the learned memory tool.
  const reader = ['ax_status', 'ax_search', 'ax_learned_memory'];
  const pages = visiblePages(reader, 'pro', {});
  assert.deepEqual(pages.filter((p) => p.group === 'learned').map((p) => p.id), ['learned-overview']);
  assert.ok(visibleGroups(pages).some((g) => g.id === 'learned'));
  assert.equal(NAV_GROUPS.find((g) => g.id === 'learned')?.label, 'Learned memory');
  assert.equal(routeFromHash('#/learned/overview', pages).page, 'learned-overview');
  assert.equal(hashFor('learned-overview'), '#/learned/overview');
  assert.equal(PAGES.find((p) => p.id === 'learned-overview')?.module, undefined);
  // Without the tool there is no group at all.
  assert.ok(!visibleGroups(visiblePages(['ax_status'], 'pro', {})).some((g) => g.id === 'learned'));
});

test('admin log page needs ax_admin', () => {
  assert.ok(!visiblePages([...CONTEXT, ...MANAGEMENT_TOOLS], 'hardcore').some((p) => p.id === 'activity-admin-log'), 'ax_logs alone is the Call log only');
  assert.deepEqual(visiblePages(['ax_admin'], 'pro').map((p) => p.id), ['activity-admin-log', 'system-environments']);
  assert.deepEqual(visiblePages(['ax_admin'], 'novice').map((p) => p.id), ['system-environments']);
  const page = PAGES.find((p) => p.id === 'activity-admin-log');
  assert.equal(page?.group, 'activity');
  assert.deepEqual(page?.tools, ['ax_admin']);
  assert.equal(page?.module, undefined);
  // It sits beside the unchanged Call log, which keeps its own tool.
  const activity = PAGES.filter((p) => p.group === 'activity').map((p) => p.id);
  assert.equal(activity.indexOf('activity-admin-log'), activity.indexOf('activity-logs') + 1);
  assert.deepEqual(PAGES.find((p) => p.id === 'activity-logs')?.tools, ['ax_logs']);
  const pages = visiblePages(['ax_logs', 'ax_admin'], 'pro');
  assert.equal(routeFromHash('#/activity/admin-log', pages).page, 'activity-admin-log');
  assert.equal(routeFromHash('#/activity/logs', pages).page, 'activity-logs');
  assert.equal(hashFor('activity-admin-log'), '#/activity/admin-log');
});

test('governance route resolves', () => {
  const tools = ['ax_status', 'ax_admin'];
  const shown = visiblePages(tools, 'pro', { governance: true });
  assert.deepEqual(routeFromHash('#/system/governance', shown), { page: 'system-governance', item: null });
  assert.equal(hashFor('system-governance'), '#/system/governance');
  const page = PAGES.find((p) => p.id === 'system-governance');
  assert.equal(page?.group, 'system');
  assert.deepEqual(page?.tools, ['ax_admin']);
  // A project that did not opt in (or an unknown answer) has no governance page and no route.
  for (const modules of [{}, { governance: false }]) {
    const pages = visiblePages(tools, 'pro', modules);
    assert.ok(!pages.some((p) => p.id === 'system-governance'), JSON.stringify(modules));
    assert.notEqual(routeFromHash('#/system/governance', pages).page, 'system-governance');
  }
  // The admin grant is needed as well.
  assert.ok(!visiblePages(['ax_status'], 'hardcore', { governance: true }).some((p) => p.id === 'system-governance'));
});
