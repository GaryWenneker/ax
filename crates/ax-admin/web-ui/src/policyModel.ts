// Rules and skills as ax-admin shows them. Server answers are checked here,
// field by field, so a page never works with a shape it did not expect.

export type PolicyKind = 'rule' | 'skill';
export type Level = 'CRITICAL' | 'WARNING' | 'INFO';

export interface PolicyItem {
  kind: PolicyKind;
  /** Rule id or skill name. */
  id: string;
  description: string;
  level: Level | null;
  scope: string;
  enabled: boolean;
  alwaysApply: boolean;
  priority: number;
  tags: string[];
  triggers: string[];
  globs: string[];
  status: string;
  group: string;
  /** Rules come with their text in the list; skills load it separately. */
  body: string | null;
}

type Fields = Record<string, unknown>;
const fields = (v: unknown): Fields => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Fields) : {});
const str = (v: unknown, fallback = ''): string => (typeof v === 'string' ? v : fallback);
const strings = (v: unknown): string[] => (Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : []);

export function levelOf(v: unknown): Level | null {
  const s = typeof v === 'string' ? v.toUpperCase() : '';
  return s === 'CRITICAL' || s === 'WARNING' || s === 'INFO' ? s : null;
}

/** First heading or first line of a Markdown body, for a one-line summary. */
export function summaryOf(body: string): string {
  // Code blocks (and their language tag) are not a summary.
  let fenced = false;
  const lines = body.split('\n').map((l) => l.trim()).filter((l) => {
    if (l.startsWith('```') || l.startsWith('~~~')) { fenced = !fenced; return false; }
    return !fenced && l !== '';
  });
  const heading = lines.find((l) => l.startsWith('#'));
  const text = lines.find((l) => !l.startsWith('#') && !l.startsWith('>') && !l.startsWith('---') && !l.startsWith('|'));
  return (text ?? heading ?? '').replace(/^#+\s*/, '').replace(/[*_`]/g, '').slice(0, 220);
}

export function itemFrom(kind: PolicyKind, value: unknown): PolicyItem | null {
  const f = fields(value);
  const id = str(kind === 'rule' ? f.id : f.name ?? f.id);
  if (!id) return null;
  const body = typeof f.body === 'string' ? f.body : null;
  return {
    kind,
    id,
    description: str(f.description) || (body ? summaryOf(body) : ''),
    level: levelOf(f.level),
    scope: str(f.scope, 'project'),
    enabled: f.enabled !== false,
    alwaysApply: f.alwaysApply === true,
    priority: typeof f.priority === 'number' && Number.isFinite(f.priority) ? f.priority : 60,
    tags: strings(f.tags),
    triggers: strings(f.triggers),
    globs: strings(f.globs),
    status: str(f.status),
    group: str(f.group),
    body,
  };
}

/** `ax_rules` without a prompt: `{ rules: [...] }`. */
export function rulesFrom(structured: unknown): PolicyItem[] {
  const list = fields(structured).rules;
  return Array.isArray(list) ? list.map((r) => itemFrom('rule', r)).filter((r): r is PolicyItem => r !== null) : [];
}

/** `ax_skill` without a name: `{ skills: [...] }`. */
export function skillsFrom(structured: unknown): PolicyItem[] {
  const list = fields(structured).skills;
  return Array.isArray(list) ? list.map((s) => itemFrom('skill', s)).filter((s): s is PolicyItem => s !== null) : [];
}

export interface PolicyFilter {
  text: string;
  level: Level | 'all';
  state: 'all' | 'enabled' | 'disabled';
  /** `pending`: only items whose status waits for approval. */
  review: 'all' | 'pending';
  scope: string;
  /** Catalog group id, or 'all'. */
  group: string;
}

export const NO_FILTER: PolicyFilter = { text: '', level: 'all', state: 'all', review: 'all', scope: 'all', group: 'all' };

/** The item waits for approval (`status: pending`); the matcher skips it until then. */
export function isPending(item: Pick<PolicyItem, 'status'>): boolean {
  return item.status.trim().toLowerCase() === 'pending';
}

/** The item was rejected in review (`status: rejected`); kept, and skipped by the matcher. */
export function isRejected(item: Pick<PolicyItem, 'status'>): boolean {
  return item.status.trim().toLowerCase() === 'rejected';
}

/** A stored filter from an older version may miss fields; fill them in. */
export function filterFrom(stored: Partial<PolicyFilter> | null | undefined): PolicyFilter {
  return { ...NO_FILTER, ...(stored ?? {}) };
}

const LEVEL_ORDER: Record<string, number> = { CRITICAL: 0, WARNING: 1, INFO: 2 };
const levelRank = (item: PolicyItem): number => LEVEL_ORDER[item.level ?? ''] ?? 3;

/**
 * Filters only. `keep` names items that stay listed whatever the state
 * filter says (a row switched off under "On" does not vanish under the hand).
 */
export function filterItems(items: readonly PolicyItem[], filter: PolicyFilter, keep: ReadonlySet<string> = new Set()): PolicyItem[] {
  const f = filterFrom(filter);
  const words = f.text.toLowerCase().split(/\s+/).filter(Boolean);
  return items
    .filter((item) => f.level === 'all' || item.level === f.level)
    .filter((item) => f.state === 'all' || keep.has(item.id) || (f.state === 'enabled') === item.enabled)
    .filter((item) => f.review === 'all' || keep.has(item.id) || isPending(item))
    .filter((item) => f.scope === 'all' || item.scope === f.scope)
    .filter((item) => f.group === 'all' || item.group === f.group)
    .filter((item) => {
      if (words.length === 0) return true;
      const hay = `${item.id} ${item.description} ${item.tags.join(' ')} ${item.triggers.join(' ')} ${item.group}`.toLowerCase();
      return words.every((w) => hay.includes(w));
    });
}

// ---------- Sorting and grouping ----------

export type SortKey = 'name' | 'level' | 'priority' | 'scope';
export type SortDir = 'asc' | 'desc';
export interface PolicySort { key: SortKey; dir: SortDir }
export const DEFAULT_SORT: PolicySort = { key: 'name', dir: 'asc' };

/**
 * A fixed order that never looks at the on/off state, so switching an item
 * never moves it. Ties fall back to the id, so the order is total.
 */
export function sortItems(items: readonly PolicyItem[], sort: PolicySort = DEFAULT_SORT): PolicyItem[] {
  const sign = sort.dir === 'desc' ? -1 : 1;
  const byId = (a: PolicyItem, b: PolicyItem) => a.id.localeCompare(b.id);
  return [...items].sort((a, b) => {
    let c = 0;
    switch (sort.key) {
      case 'level': c = levelRank(a) - levelRank(b) || b.priority - a.priority; break;
      case 'priority': c = b.priority - a.priority; break;
      case 'scope': c = a.scope.localeCompare(b.scope); break;
      case 'name': break;
    }
    return sign * (c || byId(a, b));
  });
}

export interface GroupDef { id: string; label: string; order: number; aliases: string[] }

/** The group catalog the server sends next to the list (`groups`). */
export function groupsFrom(structured: unknown): GroupDef[] {
  const list = fields(structured).groups;
  if (!Array.isArray(list)) return [];
  return list
    .map((g) => fields(g))
    .filter((g) => typeof g.id === 'string' && g.id !== '')
    .map((g) => ({
      id: g.id as string,
      label: str(g.label) || (g.id as string),
      order: typeof g.order === 'number' ? g.order : 999,
      aliases: strings(g.aliases),
    }))
    .sort((a, b) => a.order - b.order);
}

export const UNGROUPED = 'ungrouped';

/**
 * The catalog group of an item, as the Command Center resolves it: a known
 * stored group wins, else a name or tag alias, else ungrouped. Without a
 * catalog (older server) the stored group is used as is.
 */
export function resolveGroup(item: Pick<PolicyItem, 'id' | 'group' | 'tags'>, catalog: readonly GroupDef[]): string {
  const stored = item.group.trim();
  if (catalog.length === 0) return stored || UNGROUPED;
  if (stored) return catalog.some((g) => g.id === stored) ? stored : UNGROUPED;
  const name = item.id.toLowerCase();
  const tags = item.tags.map((t) => t.trim().toLowerCase());
  for (const g of catalog) {
    if (g.id === UNGROUPED) continue;
    if (g.aliases.some((a) => a.toLowerCase() === name || tags.includes(a.toLowerCase()))) return g.id;
  }
  return UNGROUPED;
}

/** Items with their group resolved against the catalog. */
export function withGroups(items: readonly PolicyItem[], catalog: readonly GroupDef[]): PolicyItem[] {
  return items.map((item) => ({ ...item, group: resolveGroup(item, catalog) }));
}

export function groupLabel(id: string, catalog: readonly GroupDef[]): string {
  if (id === UNGROUPED) return catalog.find((g) => g.id === id)?.label ?? 'Ungrouped';
  return catalog.find((g) => g.id === id)?.label ?? id;
}

/** Groups that hold at least one item, in catalog order; unknown ones after, ungrouped last. */
export function groupOptions(items: readonly PolicyItem[], catalog: readonly GroupDef[]): { id: string; label: string; count: number }[] {
  const counts = new Map<string, number>();
  for (const item of items) counts.set(item.group, (counts.get(item.group) ?? 0) + 1);
  return groupOrder([...counts.keys()], catalog).map((id) => ({ id, label: groupLabel(id, catalog), count: counts.get(id) ?? 0 }));
}

function groupOrder(ids: readonly string[], catalog: readonly GroupDef[]): string[] {
  const rank = (id: string) => (id === UNGROUPED ? Number.MAX_SAFE_INTEGER : catalog.find((g) => g.id === id)?.order ?? Number.MAX_SAFE_INTEGER - 1);
  return [...ids].sort((a, b) => rank(a) - rank(b) || a.localeCompare(b));
}

export type GroupBy = 'none' | 'group' | 'level' | 'scope';

export interface Section { id: string; label: string; items: PolicyItem[] }

/** The list in sections, each sorted; `none` gives one section with id ''. */
export function sectionsOf(items: readonly PolicyItem[], by: GroupBy, sort: PolicySort, catalog: readonly GroupDef[]): Section[] {
  const sorted = sortItems(items, sort);
  if (by === 'none') return [{ id: '', label: '', items: sorted }];
  const keyOf = (item: PolicyItem): string => (by === 'group' ? item.group : by === 'scope' ? item.scope : item.level ?? 'none');
  const buckets = new Map<string, PolicyItem[]>();
  for (const item of sorted) {
    const key = keyOf(item);
    const bucket = buckets.get(key);
    if (bucket) bucket.push(item); else buckets.set(key, [item]);
  }
  const keys = [...buckets.keys()];
  const ordered = by === 'group'
    ? groupOrder(keys, catalog)
    : by === 'level'
      ? keys.sort((a, b) => (LEVEL_ORDER[a] ?? 3) - (LEVEL_ORDER[b] ?? 3))
      : keys.sort((a, b) => a.localeCompare(b));
  const label = (key: string) => (by === 'group' ? groupLabel(key, catalog) : by === 'level' ? (key === 'none' ? 'No level' : key.toLowerCase()) : key);
  return ordered.map((key) => ({ id: key, label: label(key), items: buckets.get(key) ?? [] }));
}

export function scopesOf(items: readonly PolicyItem[]): string[] {
  return [...new Set(items.map((i) => i.scope))].sort();
}

export interface PolicyCounts {
  total: number;
  enabled: number;
  disabled: number;
  critical: number;
  always: number;
  /** Items that wait for approval. */
  pending: number;
}

export function countItems(items: readonly PolicyItem[]): PolicyCounts {
  return {
    total: items.length,
    enabled: items.filter((i) => i.enabled).length,
    disabled: items.filter((i) => !i.enabled).length,
    critical: items.filter((i) => i.level === 'CRITICAL').length,
    always: items.filter((i) => i.alwaysApply).length,
    pending: items.filter(isPending).length,
  };
}

// ---------- Editing ----------

export interface Draft {
  id: string;
  description: string;
  level: Level;
  alwaysApply: boolean;
  enabled: boolean;
  priority: string;
  triggers: string;
  globs: string;
  tags: string;
  body: string;
}

export function draftFrom(item: PolicyItem | null, body: string): Draft {
  return {
    id: item?.id ?? '',
    description: item?.kind === 'skill' ? item.description : '',
    level: item?.level ?? 'WARNING',
    alwaysApply: item?.alwaysApply ?? false,
    enabled: item?.enabled ?? true,
    priority: String(item?.priority ?? 60),
    triggers: (item?.triggers ?? []).join(', '),
    globs: (item?.globs ?? []).join(', '),
    tags: (item?.tags ?? []).join(', '),
    body,
  };
}

const list = (text: string): string[] => text.split(',').map((s) => s.trim()).filter(Boolean);

/** An error message, or null when the draft can be saved. */
export function draftProblem(kind: PolicyKind, draft: Draft): string | null {
  const id = draft.id.trim();
  if (!id) return kind === 'rule' ? 'Give the rule an id.' : 'Give the skill a name.';
  if (id.length > 128 || !/^[a-zA-Z0-9][a-zA-Z0-9._-]*$/.test(id) || id.includes('..')) {
    return 'Use letters, digits, dots, dashes and underscores only (no spaces or slashes).';
  }
  const priority = Number(draft.priority);
  if (!Number.isInteger(priority) || priority < 0 || priority > 100) return 'Priority is a whole number from 0 to 100.';
  if (!draft.body.trim()) return 'The text cannot be empty.';
  return null;
}

/**
 * The `item` argument of `ax_policy_manage` save. The scope is the project
 * unless the item lives elsewhere and the connection may change it there.
 */
export function itemArgument(kind: PolicyKind, draft: Draft, scope = 'project'): { frontmatter: Record<string, unknown>; body: string } {
  const common = {
    alwaysApply: draft.alwaysApply,
    enabled: draft.enabled,
    priority: Number(draft.priority),
    tags: list(draft.tags),
    triggers: list(draft.triggers),
    globs: list(draft.globs),
    scope,
  };
  const frontmatter = kind === 'rule'
    ? { id: draft.id.trim(), level: draft.level, ...common }
    : { name: draft.id.trim(), description: draft.description.trim(), ...common };
  return { frontmatter, body: draft.body };
}

/**
 * The scopes besides the project that this connection may change, from the
 * answer of `ax_global_policy` describe: the server lists them for whoever
 * may change global policy. An older server lists none, and so does anything
 * unreadable.
 */
export function wideScopesFrom(structured: unknown): string[] {
  const f = fields(structured);
  if (fields(f.can).manage !== true) return [];
  return strings(f.policyScopes).filter((scope) => scope !== '' && scope !== 'project');
}

const SCOPE_NAME: Record<string, string> = {
  project: 'Project',
  company: 'Company',
  workspace: 'Workspace',
  private_user: 'Private, user',
  private_project: 'Private, project',
};

/** A scope as a person reads it: "Private, user". An unknown one is shown as it is. */
export function scopeName(scope: string): string {
  return SCOPE_NAME[scope] ?? scope;
}

/** Who gets an item of this scope, to end the sentence "It applies to ...". */
export function scopeReach(scope: string): string {
  switch (scope) {
    case 'project': return 'this project';
    case 'company': return 'every project on the computer behind this connection';
    case 'workspace': return 'every project of this workspace';
    case 'private_user': return 'every project of its user on the computer behind this connection, and is never shared through git';
    case 'private_project': return 'this project on the computer behind this connection only, and is never shared through git';
    default: return `the ${scope} scope`;
  }
}

/**
 * Why an item cannot be changed from here, or null. Project rules and skills
 * can be changed with the admin grant. One of another scope belongs to a
 * computer, not to the project: it can be changed when the server lists its
 * scope in `wide` (see `wideScopesFrom`).
 */
export function readOnlyReason(item: Pick<PolicyItem, 'scope' | 'kind'>, wide: readonly string[] = []): string | null {
  if (item.scope === 'project' || wide.includes(item.scope)) return null;
  const what = item.kind === 'skill' ? 'skill' : 'rule';
  const where = item.scope === 'company' ? 'the company scope, shared by all projects on that computer'
    : item.scope.startsWith('private') ? `a private scope (${item.scope})`
    : `the ${item.scope} scope`;
  return `This ${what} is in ${where}. Changing it from here needs the right to change global policy, on a server with a current Ax; this connection can change project ${what}s only. It can also be changed with ax on the computer it belongs to.`;
}

// ---------- Agents: the third kind of policy ----------

export type ExportState = 'written' | 'none' | 'conflict';

/** One agent definition as `ax_agents` lists it. */
export interface AgentItem {
  name: string;
  description: string;
  model: string;
  /** Tool names, whether the file writes them as one text or as a list. */
  tools: string[];
  maxTurns: number | null;
  enabled: boolean;
  status: string;
  scope: string;
  /** The copy in the IDE folder: written by Ax, absent, or a file Ax may not touch. */
  exportState: ExportState;
  exportPath: string;
  exportReason: string;
  /** `private_user` when a personal agent of the same name shadows this one for the user; else empty. */
  shadowedBy: string;
}

/** One host copy of a personal agent (`~/.copilot/agents/<name>.agent.md`) and its state. */
export interface HostCopy {
  host: string;
  path: string;
  /** `unchanged` (current), `stale`, `missing`, `written`, `removed` or `conflict` (a hand-written file is in the way). */
  state: string;
  reason: string;
}

/** A personal agent (`~/.ax/private_policy/agents`, scope `private_user`) as `ax_agents` lists it. */
export interface PrivateAgentItem {
  name: string;
  description: string;
  model: string;
  enabled: boolean;
  /** `~/.ax/private_policy/agents/<name>.md`. */
  path: string;
  /** A project agent has the same name: this one wins for the user. */
  shadows: boolean;
  hostCopies: HostCopy[];
}

/** The id a personal agent has in the page's address, beside project names and `global:<id>`. */
export const PRIVATE_PREFIX = 'private:';

/** A file in the IDE folder that no agent in policy is named after. */
export interface UnmanagedAgent { name: string; path: string }

/** A policy file Ax could not use: its path in the project and why. */
export interface AgentProblem { path: string; reason: string }

/** How a found file stands to policy: importable, a name that is taken, or a file Ax cannot read. */
export type FoundState = 'new' | 'conflict' | 'unreadable';

/** An agent file on the server's computer that policy does not hold. */
export interface FoundAgent {
  /** `project`, `user` or another client's id. */
  source: string;
  sourceLabel: string;
  path: string;
  /** The name the agent gets in policy. */
  name: string;
  /** The name the file gives, when Ax has to rewrite it. */
  declaredName: string;
  description: string;
  state: FoundState;
  reason: string;
}

export interface AgentList { agents: AgentItem[]; privateAgents: PrivateAgentItem[]; unmanaged: UnmanagedAgent[]; found: FoundAgent[]; problems: AgentProblem[] }

/** Personal agents from `ax_agents` (`private`). Malformed rows are left out. */
export function privateAgentsFrom(value: unknown): PrivateAgentItem[] {
  return (Array.isArray(value) ? value : []).map((v): PrivateAgentItem | null => {
    const f = fields(v);
    const name = str(f.name);
    if (!name) return null;
    const hostCopies = (Array.isArray(f.exports) ? f.exports : []).map((e): HostCopy => {
      const x = fields(e);
      return { host: str(x.host), path: str(x.path), state: str(x.state), reason: str(x.reason) };
    }).filter((x) => x.path !== '');
    return {
      name, description: str(f.description), model: str(f.model), enabled: f.enabled !== false,
      path: str(f.path), shadows: f.shadows === true, hostCopies,
    };
  }).filter((a): a is PrivateAgentItem => a !== null).sort((a, b) => a.name.localeCompare(b.name));
}

/** How a host copy of a personal agent stands, in words. */
export function hostCopyNote(copy: HostCopy): { tone: 'ok' | 'warn' | undefined; text: string } {
  const host = copy.host === 'copilot' ? 'GitHub Copilot' : copy.host === 'claude' ? 'Claude Code' : copy.host;
  switch (copy.state) {
    case 'unchanged':
    case 'written': return { tone: 'ok', text: `${host} reads the copy ax generated at ${copy.path}.` };
    case 'stale': return { tone: 'warn', text: `${copy.path} is an older generated copy; ax writes it again at the next policy index.` };
    case 'missing': return { tone: 'warn', text: `${copy.path} is not written yet; ax writes it at the next policy index.` };
    case 'conflict': return { tone: 'warn', text: copy.reason || `${copy.path} is a hand-written file; ax leaves it.` };
    default: return { tone: undefined, text: `${copy.path}: ${copy.state}` };
  }
}

const foundStateOf = (v: unknown): FoundState => (v === 'conflict' || v === 'unreadable' ? v : 'new');

/** The files of one source together, in the order the server gave. */
export function groupFound(found: readonly FoundAgent[]): { source: string; label: string; files: FoundAgent[] }[] {
  const groups: { source: string; label: string; files: FoundAgent[] }[] = [];
  for (const file of found) {
    const group = groups.find((g) => g.source === file.source);
    if (group) group.files.push(file);
    else groups.push({ source: file.source, label: file.sourceLabel || file.source, files: [file] });
  }
  return groups;
}

/** A name no agent has yet: `helper`, then `helper-2`, `helper-3`. Cut to the 64 characters a name may have. */
export function freeAgentName(name: string, taken: readonly string[]): string {
  if (!taken.includes(name)) return name;
  for (let n = 2; ; n += 1) {
    const suffix = `-${n}`;
    const next = `${name.slice(0, 64 - suffix.length)}${suffix}`;
    if (!taken.includes(next)) return next;
  }
}

/** What an import does to the file, in words. */
export function importEffect(file: FoundAgent): string {
  const place = `.claude/agents/${file.name}.md`;
  // A personal agent stays personal (T-015).
  if (file.source === 'copilot-user' || file.source === 'user') {
    return `Kept as your personal agent in ~/.ax/private_policy/agents/${file.name}.md, not in this project. ${file.path} is backed up and becomes the copy ax generates.`;
  }
  if (file.source !== 'project') return `Copied into policy. ${file.path} stays as it is.`;
  return file.path === place ? 'Ax manages this file from now on.' : `Moves to ${place}, where Ax writes its agents.`;
}

/** Tool names from `Read, Grep` or from `["Read", "Grep"]`. */
export function toolsOf(v: unknown): string[] {
  if (typeof v === 'string') return list(v);
  return strings(v).map((s) => s.trim()).filter(Boolean);
}

const exportStateOf = (v: unknown): ExportState => (v === 'written' || v === 'conflict' ? v : 'none');

export function agentFrom(value: unknown): AgentItem | null {
  const f = fields(value);
  const name = str(f.name);
  if (!name) return null;
  const exported = fields(f.export);
  const turns = typeof f.maxTurns === 'number' && Number.isInteger(f.maxTurns) && f.maxTurns > 0 ? f.maxTurns : null;
  return {
    name,
    description: str(f.description),
    model: str(f.model),
    tools: toolsOf(f.tools),
    maxTurns: turns,
    enabled: f.enabled !== false,
    status: str(f.status, 'approved'),
    scope: str(f.scope, 'project'),
    exportState: exportStateOf(exported.state),
    exportPath: str(exported.path),
    exportReason: str(exported.reason),
    shadowedBy: str(f.shadowedBy),
  };
}

/** The answer of `ax_agents` without a name. Malformed rows are left out. */
export function agentsFrom(structured: unknown): AgentList {
  const f = fields(structured);
  const agents = (Array.isArray(f.agents) ? f.agents : []).map(agentFrom).filter((a): a is AgentItem => a !== null);
  const unmanaged = (Array.isArray(f.unmanaged) ? f.unmanaged : [])
    .map((v) => { const u = fields(v); return { name: str(u.name), path: str(u.path) }; })
    .filter((u) => u.name !== '');
  const problems = (Array.isArray(f.problems) ? f.problems : [])
    .map((v) => { const p = fields(v); return { path: str(p.path), reason: str(p.reason) }; })
    .filter((p) => p.path !== '' || p.reason !== '');
  const found = (Array.isArray(f.found) ? f.found : [])
    .map((v): FoundAgent => {
      const u = fields(v);
      return {
        source: str(u.source), sourceLabel: str(u.sourceLabel), path: str(u.path), name: str(u.name),
        declaredName: str(u.declaredName), description: str(u.description), state: foundStateOf(u.state), reason: str(u.reason),
      };
    })
    .filter((u) => u.path !== '' && u.source !== '');
  return { agents, privateAgents: privateAgentsFrom(f.private), unmanaged, found, problems };
}

/** What a change did to the agent's file in the IDE folder, in words, from the server's `export`. */
export function exportNote(structured: unknown): { conflict: boolean; text: string } {
  const exported = fields(fields(structured).export);
  const state = exportStateOf(exported.state);
  const reason = str(exported.reason);
  if (state === 'conflict') return { conflict: true, text: reason || 'A file Ax does not manage is in the way in the IDE folder.' };
  if (state === 'written') return { conflict: false, text: `It is in ${str(exported.path) || 'the IDE folder'}.` };
  return { conflict: false, text: reason ? `Not in the IDE folder: ${reason}.` : 'It is not in the IDE folder.' };
}

export type AgentStateFilter = 'all' | 'enabled' | 'disabled';

/** Agents that match the text (name, description, model or a tool) and the state, by name. */
export function filterAgents(agents: readonly AgentItem[], text: string, state: AgentStateFilter, keep: ReadonlySet<string> = new Set()): AgentItem[] {
  const needle = text.trim().toLowerCase();
  return agents
    .filter((a) => state === 'all' || keep.has(a.name) || (state === 'enabled') === a.enabled)
    .filter((a) => !needle || [a.name, a.description, a.model, ...a.tools].some((s) => s.toLowerCase().includes(needle)))
    .sort((a, b) => a.name.localeCompare(b.name));
}

export interface AgentCounts { total: number; enabled: number; disabled: number; conflicts: number }

export function countAgents(agents: readonly AgentItem[]): AgentCounts {
  const enabled = agents.filter((a) => a.enabled).length;
  return { total: agents.length, enabled, disabled: agents.length - enabled, conflicts: agents.filter((a) => a.exportState === 'conflict').length };
}

export interface AgentDraft {
  name: string;
  description: string;
  model: string;
  tools: string;
  maxTurns: string;
  enabled: boolean;
  body: string;
  /** True when the file writes its tools as a list; saved the same way. */
  toolsAsList: boolean;
  /** The list as it came, so an untouched list keeps items that hold a comma. */
  toolsList: string[];
  /** Frontmatter keys this form does not show. They are saved back as they came. */
  extra: Record<string, unknown>;
}

const AGENT_FORM_KEYS = ['name', 'description', 'model', 'tools', 'maxTurns', 'enabled', 'status', 'scope'];

/** A draft from the frontmatter `ax_policy_manage` get returns, or an empty one. */
export function agentDraftFrom(frontmatter: unknown, body: string): AgentDraft {
  const f = fields(frontmatter);
  const extra: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(f)) if (!AGENT_FORM_KEYS.includes(key)) extra[key] = value;
  if (typeof f.status === 'string') extra.status = f.status;
  return {
    name: str(f.name),
    description: str(f.description),
    model: str(f.model),
    tools: toolsOf(f.tools).join(', '),
    maxTurns: typeof f.maxTurns === 'number' ? String(f.maxTurns) : '',
    enabled: f.enabled !== false,
    body,
    toolsAsList: Array.isArray(f.tools),
    toolsList: Array.isArray(f.tools) ? strings(f.tools) : [],
    extra,
  };
}

/** An error message, or null when the draft can be saved. The server checks the same. */
export function agentDraftProblem(draft: AgentDraft): string | null {
  const name = draft.name.trim();
  if (!name) return 'Give the agent a name.';
  if (name.length > 64 || !/^[a-z0-9-]+$/.test(name)) return 'A name is 1 to 64 characters: a-z, 0-9 and -.';
  if (!draft.description.trim()) return 'Say when to use this agent: the description is required.';
  const turns = draft.maxTurns.trim();
  if (turns && !/^[1-9][0-9]{0,8}$/.test(turns)) return 'Max turns is a positive whole number, or empty.';
  if (!draft.body.trim()) return 'The instructions cannot be empty.';
  return null;
}

/** The `item` argument of `ax_policy_manage` save with kind agent. */
export function agentArgument(draft: AgentDraft): { frontmatter: Record<string, unknown>; body: string } {
  const frontmatter: Record<string, unknown> = { ...draft.extra, name: draft.name.trim(), description: draft.description.trim(), enabled: draft.enabled, scope: 'project' };
  const tools = list(draft.tools);
  const untouched = draft.toolsAsList && draft.tools === draft.toolsList.join(', ');
  if (untouched && draft.toolsList.length > 0) frontmatter.tools = draft.toolsList;
  else if (tools.length > 0) frontmatter.tools = draft.toolsAsList ? tools : tools.join(', ');
  if (draft.model.trim()) frontmatter.model = draft.model.trim();
  if (draft.maxTurns.trim()) frontmatter.maxTurns = Number(draft.maxTurns.trim());
  return { frontmatter, body: draft.body };
}
