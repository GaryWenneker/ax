// Which pages exist, how they are grouped, and which tools each one needs. A
// page is shown only when the connected server lists at least one of its
// tools, so an older server or a weaker credential simply shows fewer pages.
// A page of an optional module is shown only while that module is on.

import type { ModuleId, Modules } from './modulesModel';
// The groups follow the five things Ax gives every agent (website order).

export type PageId =
  | 'overview'
  | 'shared-rules' | 'shared-skills' | 'shared-agents' | 'policy-specs' | 'shared-capture'
  | 'code-search' | 'code-symbol' | 'code-explore' | 'code-architecture' | 'code-files'
  | 'memory-vault' | 'memory-history' | 'memory-notes' | 'memory-intel' | 'memory-artifacts' | 'memory-sessions'
  | 'activity-logs' | 'activity-admin-log' | 'activity-preflight' | 'activity-stats' | 'activity-usage'
  | 'agent-overview' | 'agent-schedules' | 'agent-workflows' | 'agent-runs' | 'agent-events'
  | 'agent-workers' | 'agent-vendors' | 'agent-budgets' | 'agent-audit'
  | 'intelligence-overview' | 'intelligence-providers' | 'intelligence-models' | 'intelligence-credentials' | 'intelligence-capabilities' | 'intelligence-routing' | 'intelligence-policies' | 'intelligence-budgets' | 'intelligence-usage' | 'intelligence-cache' | 'intelligence-jobs' | 'intelligence-schedules' | 'intelligence-evaluations' | 'intelligence-learning' | 'intelligence-proposals' | 'intelligence-audit' | 'intelligence-settings'
  | 'learned-overview' | 'learned-knowledge' | 'learned-conflicts' | 'learned-datasets' | 'learned-training' | 'learned-evaluations'
  | 'system-operations' | 'system-offline' | 'system-settings' | 'system-governance' | 'system-environments' | 'tools';

export type SectionId = 'home' | 'memory' | 'code' | 'specs' | 'shared' | 'independence' | 'intelligence' | 'environment' | 'system';

export interface SectionDef {
  id: SectionId;
  /** The pillar name, used as the page eyebrow and on the Overview. */
  label: string;
  icon: string;
  /** One line on what the pillar gives an agent. */
  promise?: string;
}

// The pillars: each page belongs to one, shown as its eyebrow and on the Overview.
export const SECTIONS: readonly SectionDef[] = [
  { id: 'home', label: 'Overview', icon: 'home' },
  { id: 'shared', label: 'Shared Intelligence', icon: 'organization', promise: 'Decisions, guidelines and lessons learned for every developer, team and agent.' },
  { id: 'code', label: 'Code Intelligence', icon: 'type-hierarchy', promise: 'Structure, dependencies and relationships, without re-analysing the codebase.' },
  { id: 'memory', label: 'Persistent Memory', icon: 'database', promise: 'Sessions, fixes, decisions and instructions. No agent starts from zero again.' },
  { id: 'specs', label: 'Spec-Driven Development', icon: 'checklist', promise: 'Specs, plans, revision history and validation, connected to the implementation.' },
  { id: 'independence', label: 'AI Independence', icon: 'unlock', promise: 'Not tied to one model, vendor or IDE. The organisation owns its context.' },
  { id: 'intelligence', label: 'AX Intelligence', icon: 'sparkle', promise: 'Optional analysis of the context Ax delivers, with your own keys and a hard budget.' },
  { id: 'environment', label: 'Environment', icon: 'server-environment' },
  { id: 'system', label: 'System', icon: 'tools' },
];

/** The sidebar groups, in the order of the Command Center: what a person manages first. */
export type NavGroupId = 'home' | 'policy' | 'agents' | 'code' | 'reference' | 'activity' | 'intelligence' | 'learned' | 'system';

export interface NavGroupDef {
  id: NavGroupId;
  label: string;
}

export const NAV_GROUPS: readonly NavGroupDef[] = [
  { id: 'home', label: 'Overview' },
  { id: 'policy', label: 'Policy' },
  { id: 'agents', label: 'Orchestration' },
  { id: 'code', label: 'Code' },
  { id: 'reference', label: 'Reference' },
  { id: 'activity', label: 'Activity' },
  { id: 'intelligence', label: 'Intelligence' },
  { id: 'learned', label: 'Learned memory' },
  { id: 'system', label: 'System' },
];

/**
 * How much of Ax the interface shows. A playful name for a serious idea: a
 * newcomer sees the essentials, an expert every switch. Each mode includes
 * everything of the modes before it.
 */
export type Mode = 'novice' | 'pro' | 'hardcore';

export interface ModeDef {
  id: Mode;
  label: string;
  tagline: string;
  description: string;
  icon: string;
}

export const MODES: readonly ModeDef[] = [
  { id: 'novice', label: 'Novice', tagline: 'Training wheels on.', description: 'The essentials: overview, finding things, reading rules and skills and switching them on or off.', icon: 'mortar-board' },
  { id: 'pro', label: 'Pro', tagline: 'The good stuff, no clutter.', description: 'Adds editing, capture, symbols, architecture, sessions, index & sync and usage.', icon: 'rocket' },
  { id: 'hardcore', label: 'Hardcore', tagline: 'Every switch, every wire. You asked for it.', description: 'Everything: every tool, the call log, files, raw JSON and the durable store.', icon: 'flame' },
];

const MODE_RANK: Record<Mode, number> = { novice: 0, pro: 1, hardcore: 2 };

/** True when `mode` shows what needs `needed`. */
export function modeAllows(mode: Mode, needed: Mode): boolean {
  return MODE_RANK[mode] >= MODE_RANK[needed];
}

export function modeFrom(value: unknown): Mode {
  return value === 'novice' || value === 'pro' || value === 'hardcore' ? value : 'pro';
}

export interface PageDef {
  id: PageId;
  /** The lowest mode that shows this page. */
  mode: Mode;
  label: string;
  icon: string;
  /** The pillar: the page eyebrow. */
  section: SectionId;
  /** The sidebar group. */
  group: NavGroupId;
  /** The address of the page, without the leading "#". */
  path: string;
  /** One of these tools must be listed. Empty: always shown. */
  tools: readonly string[];
  /** Short text for the command palette. */
  hint: string;
  /** The optional module the page belongs to: hidden, with its route, while that module is off. */
  module?: ModuleId;
}

export const PAGES: readonly PageDef[] = [
  { id: 'overview', mode: 'novice', label: 'Overview', icon: 'home', section: 'home', group: 'home', path: '/overview', tools: ['ax_status'], hint: 'Health of every pillar' },
  { id: 'shared-rules', mode: 'novice', label: 'Rules', icon: 'law', section: 'shared', group: 'policy', path: '/shared/rules', tools: ['ax_rules'], hint: 'Rules every agent follows' },
  { id: 'shared-skills', mode: 'novice', label: 'Skills', icon: 'book', section: 'shared', group: 'policy', path: '/shared/skills', tools: ['ax_skill'], hint: 'Workflows handed to agents' },
  // `ax_policy_manage` keeps the page for an admin of an older server; the page then says it needs a newer Ax.
  { id: 'shared-agents', mode: 'pro', label: 'Agents', icon: 'hubot', section: 'shared', group: 'policy', path: '/shared/agents', tools: ['ax_agents', 'ax_policy_manage'], hint: 'Agent definitions for the IDE' },
  { id: 'policy-specs', mode: 'novice', label: 'Specs & plans', icon: 'checklist', section: 'specs', group: 'policy', path: '/policy/specs', tools: ['ax_specs'], hint: 'Read, change and approve the agreements' },
  { id: 'shared-capture', mode: 'pro', label: 'Capture', icon: 'lightbulb', section: 'shared', group: 'policy', path: '/shared/capture', tools: ['ax_policy_capture'], hint: 'Turn a sentence into a rule' },
  { id: 'agent-overview', mode: 'pro', label: 'Overview', icon: 'dashboard', section: 'independence', group: 'agents', path: '/agents/overview', tools: ['ax_orchestration'], hint: 'What runs now, what is blocked, and whether runs can execute', module: 'orchestration' },
  { id: 'agent-schedules', mode: 'pro', label: 'Schedules', icon: 'calendar', section: 'independence', group: 'agents', path: '/agents/schedules', tools: ['ax_orchestration'], hint: 'When agents run', module: 'orchestration' },
  { id: 'agent-workflows', mode: 'pro', label: 'Workflows', icon: 'type-hierarchy-sub', section: 'independence', group: 'agents', path: '/agents/workflows', tools: ['ax_orchestration'], hint: 'Several agents in a checked graph', module: 'orchestration' },
  { id: 'agent-runs', mode: 'pro', label: 'Runs', icon: 'play', section: 'independence', group: 'agents', path: '/agents/runs', tools: ['ax_orchestration'], hint: 'What ran, with state, output and cost', module: 'orchestration' },
  { id: 'agent-events', mode: 'pro', label: 'Events', icon: 'pulse', section: 'independence', group: 'agents', path: '/agents/events', tools: ['ax_orchestration'], hint: 'The events that can start schedules', module: 'orchestration' },
  { id: 'agent-workers', mode: 'pro', label: 'Workers', icon: 'server', section: 'independence', group: 'agents', path: '/agents/workers', tools: ['ax_orchestration'], hint: 'What can execute runs', module: 'orchestration' },
  { id: 'agent-vendors', mode: 'pro', label: 'Vendors', icon: 'plug', section: 'independence', group: 'agents', path: '/agents/vendors', tools: ['ax_orchestration'], hint: 'What ax can do with each vendor', module: 'orchestration' },
  { id: 'agent-budgets', mode: 'pro', label: 'Budgets', icon: 'credit-card', section: 'independence', group: 'agents', path: '/agents/budgets', tools: ['ax_orchestration'], hint: 'How many runs and how much money per period', module: 'orchestration' },
  { id: 'agent-audit', mode: 'pro', label: 'Audit trail', icon: 'history', section: 'independence', group: 'agents', path: '/agents/audit', tools: ['ax_orchestration'], hint: 'Who changed, started or stopped what', module: 'orchestration' },
  { id: 'code-search', mode: 'novice', label: 'Search', icon: 'search', section: 'code', group: 'code', path: '/code/search', tools: ['ax_search'], hint: 'Find symbols' },
  { id: 'code-symbol', mode: 'pro', label: 'Symbol', icon: 'symbol-class', section: 'code', group: 'code', path: '/code/symbol', tools: ['ax_node', 'ax_callers', 'ax_callees', 'ax_impact'], hint: 'Source, callers, callees, impact' },
  { id: 'code-explore', mode: 'novice', label: 'Explore', icon: 'compass', section: 'code', group: 'code', path: '/code/explore', tools: ['ax_explore'], hint: 'Ask how something works' },
  { id: 'code-architecture', mode: 'pro', label: 'Architecture', icon: 'graph', section: 'code', group: 'code', path: '/code/architecture', tools: ['ax_insights', 'ax_report'], hint: 'Communities, hubs, surprising links' },
  { id: 'code-files', mode: 'pro', label: 'Files', icon: 'files', section: 'code', group: 'code', path: '/code/files', tools: ['ax_files'], hint: 'Indexed files' },
  { id: 'memory-vault', mode: 'novice', label: 'Vault', icon: 'database', section: 'memory', group: 'reference', path: '/memory/vault', tools: ['ax_memory_manage', 'ax_recall', 'ax_history', 'ax_remember'], hint: 'Everything the agents remember' },
  { id: 'memory-history', mode: 'novice', label: 'History', icon: 'history', section: 'memory', group: 'reference', path: '/memory/history', tools: ['ax_history'], hint: 'What was done when: per day, topic, agent, folder or commit' },
  { id: 'memory-notes', mode: 'novice', label: 'Project memory', icon: 'notebook', section: 'memory', group: 'reference', path: '/memory/notes', tools: ['ax_project_memory'], hint: 'The index and topic notes every agent reads at the start' },
  { id: 'memory-intel', mode: 'pro', label: 'Project intelligence', icon: 'lightbulb', section: 'memory', group: 'reference', path: '/memory/intel', tools: ['ax_intel'], hint: 'Per topic: the note, memories, artifacts and turns; proposed memories' },
  { id: 'memory-artifacts', mode: 'pro', label: 'Artifacts', icon: 'files', section: 'memory', group: 'reference', path: '/memory/artifacts', tools: ['ax_artifact'], hint: 'Versioned plans, reports and overviews' },
  { id: 'memory-sessions', mode: 'pro', label: 'Sessions', icon: 'comment-discussion', section: 'memory', group: 'reference', path: '/memory/sessions', tools: ['ax_sessions', 'ax_session', 'ax_durable'], hint: 'What every agent is working on' },
  { id: 'activity-logs', mode: 'pro', label: 'Call log', icon: 'output', section: 'environment', group: 'activity', path: '/activity/logs', tools: ['ax_logs'], hint: 'What was called and answered, secrets masked' },
  // P13 decision 9: AX administrative actions only, beside the operational Call log.
  { id: 'activity-admin-log', mode: 'pro', label: 'Admin log', icon: 'shield', section: 'environment', group: 'activity', path: '/activity/admin-log', tools: ['ax_admin'], hint: 'Who changed settings, seeding and learned memory' },
  { id: 'activity-preflight', mode: 'pro', label: 'Preflight quality', icon: 'pulse', section: 'environment', group: 'activity', path: '/activity/preflight-quality', tools: ['ax_logs'], hint: 'How much of each preflight the agent used, the noise, and what was missing' },
  { id: 'activity-stats', mode: 'pro', label: 'Stats', icon: 'pulse', section: 'code', group: 'activity', path: '/activity/stats', tools: ['ax_status', 'ax_cache_status'], hint: 'Index size, languages and caches' },
  { id: 'activity-usage', mode: 'pro', label: 'Usage', icon: 'dashboard', section: 'independence', group: 'activity', path: '/activity/usage', tools: ['ax_cost', 'ax_tool_economics', 'ax_budget', 'ax_optimization_advice'], hint: 'Budget, cost and savings' },
  { id: 'intelligence-overview', mode: 'pro', label: 'Overview', icon: 'dashboard', section: 'intelligence', group: 'intelligence', path: '/intelligence/overview', tools: ['ax_intelligence'], hint: 'Level, budgets and schema' },
  { id: 'intelligence-providers', mode: 'pro', label: 'Providers', icon: 'plug', section: 'intelligence', group: 'intelligence', path: '/intelligence/providers', tools: ['ax_intelligence'], hint: 'Where a request may go' },
  { id: 'intelligence-models', mode: 'pro', label: 'Models', icon: 'chip', section: 'intelligence', group: 'intelligence', path: '/intelligence/models', tools: ['ax_intelligence'], hint: 'Listed models and prices' },
  { id: 'intelligence-credentials', mode: 'pro', label: 'Credentials', icon: 'key', section: 'intelligence', group: 'intelligence', path: '/intelligence/credentials', tools: ['ax_intelligence'], hint: 'Whether each key is found' },
  { id: 'intelligence-capabilities', mode: 'pro', label: 'Capabilities', icon: 'symbol-method', section: 'intelligence', group: 'intelligence', path: '/intelligence/capabilities', tools: ['ax_intelligence'], hint: 'Switch each capability' },
  { id: 'intelligence-routing', mode: 'pro', label: 'Routing', icon: 'git-compare', section: 'intelligence', group: 'intelligence', path: '/intelligence/routing', tools: ['ax_intelligence'], hint: 'Profile per capability' },
  { id: 'intelligence-policies', mode: 'pro', label: 'Policies', icon: 'shield', section: 'intelligence', group: 'intelligence', path: '/intelligence/policies', tools: ['ax_intelligence'], hint: 'What may leave the machine' },
  { id: 'intelligence-budgets', mode: 'pro', label: 'Budgets', icon: 'credit-card', section: 'intelligence', group: 'intelligence', path: '/intelligence/budgets', tools: ['ax_intelligence'], hint: 'Limits and what is committed' },
  { id: 'intelligence-usage', mode: 'pro', label: 'Usage', icon: 'graph-line', section: 'intelligence', group: 'intelligence', path: '/intelligence/usage', tools: ['ax_intelligence'], hint: 'Estimated and reported cost' },
  { id: 'intelligence-cache', mode: 'pro', label: 'Cache', icon: 'archive', section: 'intelligence', group: 'intelligence', path: '/intelligence/cache', tools: ['ax_intelligence'], hint: 'Kept answers' },
  { id: 'intelligence-jobs', mode: 'pro', label: 'Jobs', icon: 'run-all', section: 'intelligence', group: 'intelligence', path: '/intelligence/jobs', tools: ['ax_intelligence'], hint: 'Queued and finished work' },
  { id: 'intelligence-schedules', mode: 'pro', label: 'Schedules', icon: 'calendar', section: 'intelligence', group: 'intelligence', path: '/intelligence/schedules', tools: ['ax_intelligence'], hint: 'When capabilities run' },
  { id: 'intelligence-evaluations', mode: 'pro', label: 'Evaluations', icon: 'beaker', section: 'intelligence', group: 'intelligence', path: '/intelligence/evaluations', tools: ['ax_intelligence'], hint: 'Stored measurements' },
  { id: 'intelligence-learning', mode: 'pro', label: 'Learning', icon: 'mortar-board', section: 'intelligence', group: 'intelligence', path: '/intelligence/learning', tools: ['ax_intelligence'], hint: 'Feedback counts' },
  { id: 'intelligence-proposals', mode: 'pro', label: 'Proposals', icon: 'git-pull-request', section: 'intelligence', group: 'intelligence', path: '/intelligence/proposals', tools: ['ax_intelligence'], hint: 'Changes waiting for a decision' },
  { id: 'intelligence-audit', mode: 'pro', label: 'Audit', icon: 'checklist', section: 'intelligence', group: 'intelligence', path: '/intelligence/audit', tools: ['ax_intelligence'], hint: 'One row per request' },
  { id: 'intelligence-settings', mode: 'pro', label: 'Settings', icon: 'settings-gear', section: 'intelligence', group: 'intelligence', path: '/intelligence/settings', tools: ['ax_intelligence'], hint: 'On, off, level, offline' },
  // P13 decision 8: the Overview is shown to anyone who sees the tool; the other pages only while learned memory is on.
  { id: 'learned-overview', mode: 'pro', label: 'Overview', icon: 'dashboard', section: 'memory', group: 'learned', path: '/learned/overview', tools: ['ax_learned_memory'], hint: 'On or off and why, counts, providers and deferred parts' },
  { id: 'learned-knowledge', mode: 'pro', label: 'Knowledge', icon: 'library', section: 'memory', group: 'learned', path: '/learned/knowledge', tools: ['ax_learned_memory'], hint: 'Derived records with their lineage', module: 'learnedMemory' },
  { id: 'learned-conflicts', mode: 'pro', label: 'Conflicts', icon: 'git-merge', section: 'memory', group: 'learned', path: '/learned/conflicts', tools: ['ax_learned_memory'], hint: 'Records that disagree', module: 'learnedMemory' },
  { id: 'learned-datasets', mode: 'pro', label: 'Datasets', icon: 'table', section: 'memory', group: 'learned', path: '/learned/datasets', tools: ['ax_learned_memory'], hint: 'Manifests, quality and evidence', module: 'learnedMemory' },
  { id: 'learned-training', mode: 'pro', label: 'Training', icon: 'mortar-board', section: 'memory', group: 'learned', path: '/learned/training', tools: ['ax_learned_memory'], hint: 'Training jobs, progress and cancel', module: 'learnedMemory' },
  { id: 'learned-evaluations', mode: 'pro', label: 'Evaluations', icon: 'beaker', section: 'memory', group: 'learned', path: '/learned/evaluations', tools: ['ax_learned_memory'], hint: 'Stored evaluations, read only', module: 'learnedMemory' },
  { id: 'system-operations', mode: 'pro', label: 'Index & sync', icon: 'server-process', section: 'environment', group: 'system', path: '/system/operations', tools: ['ax_sync', 'ax_index', 'ax_policy_index'], hint: 'Re-index and reload policy' },
  { id: 'system-offline', mode: 'pro', label: 'Offline & recovery', icon: 'debug-disconnect', section: 'memory', group: 'system', path: '/system/offline', tools: ['ax_offline'], hint: 'Offline events: state, inspection, recovery, conflicts and clients' },
  { id: 'system-settings', mode: 'pro', label: 'Settings', icon: 'settings-gear', section: 'environment', group: 'system', path: '/system/settings', tools: ['ax_settings', 'ax_access', 'ax_api_keys', 'ax_seeding', 'ax_global_policy'], hint: 'Project settings, optional skills and rules, people, tokens and keys' },
  // P13 decision 9: only for a project that opted in (`governance.stateFile`); Pink Gate is shown PAUSED.
  { id: 'system-governance', mode: 'pro', label: 'Governance', icon: 'milestone', section: 'specs', group: 'system', path: '/system/governance', tools: ['ax_admin'], hint: 'Phases, owner decisions and the Pink Gate', module: 'governance' },
  { id: 'system-environments', mode: 'novice', label: 'Environments', icon: 'server-environment', section: 'environment', group: 'system', path: '/system/environments', tools: [], hint: 'Every ax on this computer: start, stop, restart, switch' },
  { id: 'tools', mode: 'hardcore', label: 'Tools', icon: 'tools', section: 'system', group: 'system', path: '/tools', tools: [], hint: 'Run any tool' },
];

/**
 * Pages the server has tools for and the mode shows (all of them without a
 * mode). A module page needs its module on in `modules`; unknown is off.
 */
export function visiblePages(toolNames: readonly string[], mode: Mode = 'hardcore', modules: Modules = {}): PageDef[] {
  const offered = new Set(toolNames);
  return PAGES.filter((page) => modeAllows(mode, page.mode)
    && (page.tools.length === 0 || page.tools.some((tool) => offered.has(tool)))
    && (page.module === undefined || modules[page.module] === true));
}

/** Sections that have at least one visible page, in order. */
export function visibleSections(pages: readonly PageDef[]): SectionDef[] {
  return SECTIONS.filter((section) => pages.some((page) => page.section === section.id));
}

/** Sidebar groups that have at least one visible page, in order. */
export function visibleGroups(pages: readonly PageDef[]): NavGroupDef[] {
  return NAV_GROUPS.filter((group) => pages.some((page) => page.group === group.id));
}

/** True when the server lists a tool that needs its admin grant (see `Tool.admin`). */
export function hasAdminAccess(tools: readonly { admin: boolean }[]): boolean {
  return tools.some((tool) => tool.admin);
}

/** Addresses from before the pillars, so bookmarks keep working. */
const LEGACY: Readonly<Record<string, PageId>> = {
  status: 'activity-stats',
  'code/index': 'activity-stats',
  search: 'code-search',
  nodes: 'code-symbol',
  explore: 'code-explore',
  insights: 'code-architecture',
  rules: 'shared-rules',
  skills: 'shared-skills',
  // SPEC-07 U5: the orchestration Agents list became the Policy Agents page.
  'agents/list': 'shared-agents',
  memory: 'memory-vault',
  sessions: 'memory-sessions',
  history: 'memory-history',
  operations: 'system-operations',
  files: 'code-files',
  usage: 'activity-usage',
  logging: 'activity-logs',
  stats: 'activity-stats',
  specs: 'policy-specs',
  'environment/operations': 'system-operations',
  'environment/files': 'code-files',
  'environment/usage': 'activity-usage',
  'environment/logs': 'activity-logs',
  tools: 'tools',
};

export interface Route {
  page: PageId;
  /** The item a page shows, e.g. a skill name: "#/shared/skills/startup". */
  item: string | null;
}

/** Reads an address such as "#/shared/skills/startup" against the visible pages. */
export function routeFromHash(hash: string, pages: readonly PageDef[]): Route {
  const path = hash.replace(/^#/, '').replace(/^\/?/, '/').replace(/\/+$/, '') || '/';
  const fallback: Route = { page: pages[0]?.id ?? 'tools', item: null };
  const legacy = LEGACY[path.slice(1)];
  if (legacy) return pages.some((p) => p.id === legacy) ? { page: legacy, item: null } : fallback;
  // The longest matching path wins, so "/shared/skills/x" is the Skills page.
  const match = [...pages]
    .sort((a, b) => b.path.length - a.path.length)
    .find((page) => path === page.path || path.startsWith(`${page.path}/`));
  if (!match) return fallback;
  const rest = path.slice(match.path.length + 1);
  let item: string | null = null;
  if (rest) {
    try {
      item = decodeURIComponent(rest);
    } catch {
      item = null;
    }
  }
  return { page: match.id, item };
}

export function hashFor(page: PageId, item: string | null = null): string {
  const def = PAGES.find((p) => p.id === page);
  const base = def?.path ?? '/tools';
  return `#${base}${item ? `/${encodeURIComponent(item)}` : ''}`;
}

/**
 * The address a page's own first-row opener writes over the current one, or null when it must not.
 * It reads the live address, not the page React last rendered: a change of page is applied in a
 * transition, so for a moment the rendered page is the one the user has just left, and its list
 * may finish loading then. That stale page must not write itself back over the new address.
 */
export function firstRowAddress(liveHash: string, page: PageId, item: string | null, pages: readonly PageDef[]): string | null {
  const target = hashFor(page, item);
  if (liveHash === target || routeFromHash(liveHash, pages).page !== page) return null;
  return target;
}

/** Kept for callers that only need the page. */
export function pageFromHash(hash: string, pages: readonly PageDef[]): PageId {
  return routeFromHash(hash, pages).page;
}
