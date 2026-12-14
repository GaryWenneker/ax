// Clean-up suggestions of the memory vault (ax_memory_manage action cleanup).
// ax counts every time a search, a recall or the pre-flight returns a memory; a
// memory that was not consulted for long is suggested here. Nothing is removed
// until the owner confirms Forget on one suggestion.

export interface CleanupSuggestion {
  id: string;
  title: string;
  memoryKind: string;
  createdMs: number;
  uses: number;
  lastUsedMs: number | null;
  idleDays: number;
  weight: number;
}

export interface CleanupPage {
  idleDays: number;
  considered: number;
  suggestions: CleanupSuggestion[];
}

/** The choices of how long a memory may go unconsulted before it is suggested. */
export const IDLE_CHOICES = ['90', '180', '365'] as const;
export const DEFAULT_IDLE = '180';
export type IdleChoice = (typeof IDLE_CHOICES)[number];

const num = (v: unknown, fallback = 0): number => (typeof v === 'number' && Number.isFinite(v) ? v : fallback);
const str = (v: unknown): string => (typeof v === 'string' ? v : '');

export function cleanupFrom(content: unknown): CleanupPage {
  const o = (content && typeof content === 'object' ? content : {}) as Record<string, unknown>;
  const list = Array.isArray(o.suggestions) ? o.suggestions : [];
  const suggestions: CleanupSuggestion[] = [];
  for (const raw of list) {
    if (!raw || typeof raw !== 'object') continue;
    const r = raw as Record<string, unknown>;
    const id = str(r.id);
    if (!id) continue;
    suggestions.push({
      id,
      title: str(r.title) || id,
      memoryKind: str(r.memoryKind),
      createdMs: num(r.createdMs),
      uses: num(r.uses),
      lastUsedMs: typeof r.lastUsedMs === 'number' ? r.lastUsedMs : null,
      idleDays: num(r.idleDays),
      weight: num(r.weight, 1),
    });
  }
  return { idleDays: num(o.idleDays, Number(DEFAULT_IDLE)), considered: num(o.considered), suggestions };
}

/** "never consulted" or "last consulted 212 days ago, 3 uses". */
export function idleLine(s: CleanupSuggestion): string {
  if (s.lastUsedMs === null || s.uses === 0) return `never consulted, made ${s.idleDays} days ago`;
  return `last consulted ${s.idleDays} ${s.idleDays === 1 ? 'day' : 'days'} ago, ${s.uses} ${s.uses === 1 ? 'use' : 'uses'}`;
}

/** How much the ranking still counts it, as a percentage. */
export function weightLabel(weight: number): string {
  return `${Math.round(weight * 100)}%`;
}

export function forgetMessage(s: CleanupSuggestion): string {
  return `${idleLine(s).replace(/^./, (c) => c.toUpperCase())}. The memory is removed from this project for every agent. This cannot be undone from here; switching it off keeps it without agents seeing it.`;
}
