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
  scope: string;
  /** Catalog group id, or 'all'. */
  group: string;
}

export const NO_FILTER: PolicyFilter = { text: '', level: 'all', state: 'all', scope: 'all', group: 'all' };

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
}

export function countItems(items: readonly PolicyItem[]): PolicyCounts {
  return {
    total: items.length,
    enabled: items.filter((i) => i.enabled).length,
    disabled: items.filter((i) => !i.enabled).length,
    critical: items.filter((i) => i.level === 'CRITICAL').length,
    always: items.filter((i) => i.alwaysApply).length,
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

/** The `item` argument of `ax_policy_manage` save. Scope is always project. */
export function itemArgument(kind: PolicyKind, draft: Draft): { frontmatter: Record<string, unknown>; body: string } {
  const common = {
    alwaysApply: draft.alwaysApply,
    enabled: draft.enabled,
    priority: Number(draft.priority),
    tags: list(draft.tags),
    triggers: list(draft.triggers),
    globs: list(draft.globs),
    scope: 'project',
  };
  const frontmatter = kind === 'rule'
    ? { id: draft.id.trim(), level: draft.level, ...common }
    : { name: draft.id.trim(), description: draft.description.trim(), ...common };
  return { frontmatter, body: draft.body };
}

/**
 * Remotely only project rules and skills can be changed; company and private
 * ones belong to one computer. Returns why an item is read-only here, or null.
 */
export function readOnlyReason(item: Pick<PolicyItem, 'scope' | 'kind'>): string | null {
  if (item.scope === 'project') return null;
  const what = item.kind === 'skill' ? 'skill' : 'rule';
  const where = item.scope === 'company' ? 'the company scope, shared by all projects on that computer'
    : item.scope.startsWith('private') ? `a private scope (${item.scope})`
    : `the ${item.scope} scope`;
  return `This ${what} is in ${where}. From here only project ${what}s can be changed; change it with ax on the computer it belongs to.`;
}
