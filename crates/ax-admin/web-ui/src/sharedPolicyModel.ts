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
}

export interface ConflictSide {
  label: string;
  path: string;
  format: string;
  author: string | null;
  date: string | null;
  commit: string | null;
  body: string;
}

export interface SharedConflict {
  kind: SharedKind;
  id: string;
  reason: 'same-id' | 'overrides-local' | string;
  summary: string;
  sides: ConflictSide[];
}

export interface SharedCatalog {
  head: string | null;
  headChangedAt: number | null;
  items: SharedItem[];
  conflicts: SharedConflict[];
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
  };
}

function sideFrom(v: unknown): ConflictSide | null {
  if (!isObj(v)) return null;
  return {
    label: str(v.label) ?? '',
    path: str(v.path) ?? '',
    format: str(v.format) ?? '',
    author: str(v.author),
    date: str(v.date),
    commit: str(v.commit),
    body: str(v.body) ?? '',
  };
}

/** The catalogue from a tool answer; `null` when the server sent none (an older ax). */
export function catalogFrom(content: unknown): SharedCatalog | null {
  if (!isObj(content) || !Array.isArray(content.items)) return null;
  const items = content.items.map(itemFrom).filter((i): i is SharedItem => i !== null);
  const conflicts = Array.isArray(content.conflicts)
    ? content.conflicts.flatMap((c): SharedConflict[] => {
      if (!isObj(c) || !KINDS.includes(c.kind as SharedKind) || typeof c.id !== 'string') return [];
      const sides = Array.isArray(c.sides) ? c.sides.map(sideFrom).filter((s): s is ConflictSide => s !== null) : [];
      return [{ kind: c.kind as SharedKind, id: c.id, reason: str(c.reason) ?? '', summary: str(c.summary) ?? '', sides }];
    })
    : [];
  return { head: str(content.head), headChangedAt: typeof content.headChangedAt === 'number' ? content.headChangedAt : null, items, conflicts };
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
  return conflicts.find((c) => c.id === item.id && c.sides.some((s) => s.path === item.path)) ?? null;
}

/** A git date (ISO) as an English date, or the empty text. */
export function dateText(iso: string | null): string {
  if (!iso) return '';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '';
  return d.toLocaleDateString(UI_LOCALE, { year: 'numeric', month: 'short', day: 'numeric' });
}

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
