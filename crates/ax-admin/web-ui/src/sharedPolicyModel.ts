/**
 * Agents, skills and rules that colleagues share through the repository, as
 * `ax_policy_index action=shared` returns them: who changed each last, in which
 * client's format, whether ax can use it as it is, and where two texts claim
 * the same id.
 */
import { UI_LOCALE } from './locale.ts';

export type SharedKind = 'rule' | 'skill' | 'agent';

export interface SharedItem {
  kind: SharedKind;
  id: string;
  description: string;
  format: string;
  formatLabel: string;
  path: string;
  shared: boolean;
  maps: boolean;
  readOnlyReason: string | null;
  mapped: Record<string, unknown>;
  body: string;
  author: string | null;
  date: string | null;
  commit: string | null;
  subject: string | null;
  byColleague: boolean;
  firstSeen: number;
  changedAt: number;
  /** How it arrived: the repository, a shared global location, or a shared ax server. */
  route: SharedRoute;
  sourceId: string | null;
  sourceName: string | null;
  sourceLocation: string | null;
  syncedAt: number | null;
  /** The same text as the policy ax uses now. */
  sameAsLocal: boolean;
}

export type SharedRoute = 'repo' | 'global' | 'server';

export interface ConflictSide {
  label: string;
  /** `repo`, `global`, `server` or `local` (ax's own policy). */
  route: string;
  /** The side ax uses now, by precedence. */
  inEffect: boolean;
  path: string;
  format: string;
  author: string | null;
  date: string | null;
  commit: string | null;
  body: string;
  /** The hash of the whole text; ignoring a conflict remembers these. */
  hash: string;
  /** The body was cut short by the catalogue: it cannot be merged safely. */
  truncated: boolean;
}

export interface SharedConflict {
  kind: SharedKind;
  id: string;
  reason: 'same-id' | 'overrides-local' | string;
  summary: string;
  sides: ConflictSide[];
}

export interface CatalogSource {
  id: string;
  name: string;
  kind: string;
  path: string;
  remote: string | null;
  lastSynced: number | null;
  lastError: string | null;
  items: number;
  exists: boolean;
}

export interface SharedCatalog {
  head: string | null;
  headChangedAt: number | null;
  items: SharedItem[];
  conflicts: SharedConflict[];
  /** Conflicts a person ignored while their texts stay the same. */
  ignoredConflicts: SharedConflict[];
  /** The shared global locations, with when each was synced. */
  sources: CatalogSource[];
}

const KINDS: readonly SharedKind[] = ['rule', 'skill', 'agent'];

const str = (v: unknown): string | null => (typeof v === 'string' ? v : null);
const num = (v: unknown): number => (typeof v === 'number' && Number.isFinite(v) ? v : 0);
const isObj = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);

function itemFrom(v: unknown): SharedItem | null {
  if (!isObj(v)) return null;
  const kind = v.kind as SharedKind;
  const id = str(v.id);
  const path = str(v.path);
  if (!KINDS.includes(kind) || !id || !path) return null;
  return {
    kind,
    id,
    path,
    description: str(v.description) ?? '',
    format: str(v.format) ?? 'ax',
    formatLabel: str(v.formatLabel) ?? str(v.format) ?? 'ax',
    shared: v.shared === true,
    maps: v.maps !== false,
    readOnlyReason: str(v.readOnlyReason),
    mapped: isObj(v.mapped) ? v.mapped : {},
    body: str(v.body) ?? '',
    author: str(v.author),
    date: str(v.date),
    commit: str(v.commit),
    subject: str(v.subject),
    byColleague: v.byColleague === true,
    firstSeen: num(v.firstSeen),
    changedAt: num(v.changedAt),
    route: v.route === 'global' || v.route === 'server' ? v.route : 'repo',
    sourceId: str(v.sourceId),
    sourceName: str(v.sourceName),
    sourceLocation: str(v.sourceLocation),
    syncedAt: typeof v.syncedAt === 'number' ? v.syncedAt : null,
    sameAsLocal: v.sameAsLocal === true,
  };
}

function sourceFrom(v: unknown): CatalogSource | null {
  if (!isObj(v) || typeof v.id !== 'string') return null;
  return {
    id: v.id,
    name: str(v.name) ?? v.id,
    kind: str(v.kind) ?? 'folder',
    path: str(v.path) ?? '',
    remote: str(v.remote),
    lastSynced: typeof v.lastSynced === 'number' ? v.lastSynced : null,
    lastError: str(v.lastError),
    items: num(v.items),
    exists: v.exists !== false,
  };
}

function sideFrom(v: unknown): ConflictSide | null {
  if (!isObj(v)) return null;
  return {
    label: str(v.label) ?? '',
    route: str(v.route) ?? 'repo',
    inEffect: v.inEffect === true,
    path: str(v.path) ?? '',
    format: str(v.format) ?? '',
    author: str(v.author),
    date: str(v.date),
    commit: str(v.commit),
    body: str(v.body) ?? '',
    hash: str(v.hash) ?? '',
    truncated: v.truncated === true,
  };
}

/** The catalogue from a tool answer; `null` when the server sent none (an older ax). */
export function catalogFrom(content: unknown): SharedCatalog | null {
  if (!isObj(content) || !Array.isArray(content.items)) return null;
  const items = content.items.map(itemFrom).filter((i): i is SharedItem => i !== null);
  const conflictList = (list: unknown): SharedConflict[] => (Array.isArray(list)
    ? list.flatMap((c): SharedConflict[] => {
      if (!isObj(c) || !KINDS.includes(c.kind as SharedKind) || typeof c.id !== 'string') return [];
      const sides = Array.isArray(c.sides) ? c.sides.map(sideFrom).filter((s): s is ConflictSide => s !== null) : [];
      return [{ kind: c.kind as SharedKind, id: c.id, reason: str(c.reason) ?? '', summary: str(c.summary) ?? '', sides }];
    })
    : []);
  const conflicts = conflictList(content.conflicts);
  const ignoredConflicts = conflictList(content.ignoredConflicts);
  const sources = Array.isArray(content.sources) ? content.sources.map(sourceFrom).filter((x): x is CatalogSource => x !== null) : [];
  return { head: str(content.head), headChangedAt: typeof content.headChangedAt === 'number' ? content.headChangedAt : null, items, conflicts, ignoredConflicts, sources };
}

/** Items of one kind: colleagues' first, then newest change, then id. */
export function itemsOf(catalog: SharedCatalog | null, kind: SharedKind): SharedItem[] {
  if (!catalog) return [];
  return catalog.items
    .filter((i) => i.kind === kind)
    .sort((a, b) => Number(b.byColleague) - Number(a.byColleague) || (b.date ?? '').localeCompare(a.date ?? '') || a.id.localeCompare(b.id) || a.path.localeCompare(b.path));
}

export function conflictsOf(catalog: SharedCatalog | null, kind: SharedKind): SharedConflict[] {
  return catalog ? catalog.conflicts.filter((c) => c.kind === kind) : [];
}

/** The chip that says whose it is. */
export function ownerLabel(item: SharedItem): string {
  // A global location or a server without git history has no owner to name.
  if (item.route !== 'repo' && !item.author) return '';
  if (!item.shared) return 'Personal, not committed';
  if (item.byColleague && item.author) return `Shared by ${item.author}`;
  if (item.author) return 'Shared by you';
  return 'Committed';
}

/** New since the last visit: changed after it. The first visit marks nothing. */
export function isNew(item: SharedItem, lastVisit: number | null): boolean {
  return lastVisit !== null && item.changedAt > lastVisit;
}

export function conflictFor(conflicts: readonly SharedConflict[], item: SharedItem): SharedConflict | null {
  return conflicts.find((c) => c.kind === item.kind && c.id === item.id
    && c.sides.some((s) => (s.route === item.route || (s.route === '' && item.route === 'repo')) && (s.path === item.path || s.path.endsWith(`/${item.path}`)))) ?? null;
}

/** The route as a short badge text. */
export function routeLabel(item: Pick<SharedItem, 'route' | 'sourceName'>): string {
  if (item.route === 'server') return `Shared by server ${item.sourceName ?? ''}`.trim();
  if (item.route === 'global') return item.sourceName ? `Global: ${item.sourceName}` : 'Global';
  return 'Repository';
}

export const ROUTE_ICON: Record<SharedRoute, string> = { repo: 'repo', global: 'globe', server: 'server' };

/** Items of one route, or all. */
export function byRoute(items: readonly SharedItem[], route: SharedRoute | 'all'): SharedItem[] {
  return route === 'all' ? [...items] : items.filter((i) => i.route === route);
}

/** How many items each route holds. */
export function routeCounts(items: readonly SharedItem[]): Record<SharedRoute | 'all', number> {
  const out = { all: items.length, repo: 0, global: 0, server: 0 };
  for (const i of items) out[i.route] += 1;
  return out;
}

/** "just now", "5 min ago", "3 h ago", "2 d ago", or "never". */
export function syncedText(ms: number | null, now: number): string {
  if (ms === null) return 'never';
  const secs = Math.max(0, Math.round((now - ms) / 1000));
  if (secs < 60) return 'just now';
  if (secs < 3600) return `${Math.floor(secs / 60)} min ago`;
  if (secs < 86_400) return `${Math.floor(secs / 3600)} h ago`;
  return `${Math.floor(secs / 86_400)} d ago`;
}

/** Whether an item can be adopted into the project: from a global location or a server, usable as it is, not already in use. */
export function canAdopt(item: SharedItem): boolean {
  return item.route !== 'repo' && item.maps && !item.sameAsLocal;
}

/** The arguments of `ax_policy_index action=adopt` for an item; server items carry their text. */
export function adoptArgs(item: SharedItem, external: readonly Record<string, unknown>[], overwrite: boolean): Record<string, unknown> | null {
  const base = { action: 'adopt', kind: item.kind, id: item.id, ...(overwrite ? { overwrite: true } : {}) };
  if (item.route === 'global' && item.sourceId) return { ...base, source: item.sourceId, path: item.path };
  if (item.route === 'server') {
    const match = external.find((x) => x.sourceId === item.sourceId && x.kind === item.kind && x.id === item.id);
    return match && typeof match.text === 'string' ? { ...base, text: match.text } : null;
  }
  return null;
}

/** A git date (ISO) as an English date, or the empty text. */
export function dateText(iso: string | null): string {
  if (!iso) return '';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '';
  return d.toLocaleDateString(UI_LOCALE, { year: 'numeric', month: 'short', day: 'numeric' });
}

/** "1 item", "3 items". */
export const itemsText = (n: number) => `${n} ${n === 1 ? 'item' : 'items'}`;

export const shortCommit = (commit: string | null) => (commit ? commit.slice(0, 7) : '');

interface KeyStore { getItem(key: string): string | null; setItem(key: string, value: string): void }

/** The time of the previous visit to this list, and records this one. */
export function takeVisit(storage: KeyStore | null, key: string, now: number): number | null {
  if (!storage) return null;
  let before: number | null = null;
  try {
    const raw = storage.getItem(key);
    const n = raw === null ? NaN : Number(raw);
    before = Number.isFinite(n) ? n : null;
    storage.setItem(key, String(now));
  } catch {
    return null;
  }
  return before;
}

/** Frontmatter ax would use, as short `key: value` lines. */
export function mappedLines(item: SharedItem): string[] {
  return Object.entries(item.mapped)
    .filter(([, v]) => v !== null && v !== undefined && !(Array.isArray(v) && v.length === 0))
    .map(([k, v]) => `${k}: ${Array.isArray(v) ? v.join(', ') : String(v)}`);
}
