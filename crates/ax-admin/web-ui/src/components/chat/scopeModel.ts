// What a chat question is about beyond its words: a period, a source (chats, commits, Vault,
// specs, rules, project memory, code), a folder, an agent, a session or a file. Chosen with
// chips in the composer or with "/" and a picker; passed to the search. Pure, so it is tested
// with node.

export type ScopeKind = 'period' | 'source' | 'folder' | 'agent' | 'session' | 'file';

export interface Scope {
  kind: ScopeKind;
  /** The value sent along: a source id, folder, agent name, session id or file path; a period's label. */
  value: string;
  /** What the chip says. */
  label: string;
  /** Period: its days (null for all time). */
  since?: string | null;
  until?: string | null;
}

export const SOURCES: readonly { value: string; label: string }[] = [
  { value: 'chats', label: 'Chats' },
  { value: 'commits', label: 'Commits' },
  { value: 'vault', label: 'Vault' },
  { value: 'specs', label: 'Specs' },
  { value: 'rules', label: 'Rules' },
  { value: 'project-memory', label: 'Project memory' },
  { value: 'code', label: 'Code' },
];

export const KIND_LABEL: Record<ScopeKind, string> = { period: 'Period', source: 'Source', folder: 'Folder', agent: 'Agent', session: 'Session', file: 'File' };
export const KIND_ICON: Record<ScopeKind, string> = { period: 'calendar', source: 'database', folder: 'folder', agent: 'hubot', session: 'comment-discussion', file: 'file' };

/** What the picker can offer; agents, folders and sessions arrive later (loaded once, cached). */
export interface ScopeCatalog {
  periods: readonly { label: string; since: string | null; until: string | null }[];
  agents: readonly string[];
  folders: readonly string[];
  sessions: readonly { id: string; title: string }[];
}

export interface ScopeOption { key: string; scope: Scope; group: string }

const keyOf = (s: Scope) => `${s.kind}:${s.value}`;
const norm = (s: string) => s.toLowerCase().normalize('NFKD').replace(/[̀-ͯ]/g, '');

/**
 * The picker's options for what was typed after "/", every word matching the option's group or
 * label (case and accents ignored). A path-like text also offers itself as a file and a folder.
 * Options already chosen are left out.
 */
export function scopeOptions(query: string, catalog: ScopeCatalog, chosen: readonly Scope[] = [], max = 40): ScopeOption[] {
  const all: Scope[] = [
    ...catalog.periods.map((p) => ({ kind: 'period' as const, value: p.label, label: p.label, since: p.since, until: p.until })),
    ...SOURCES.map((s) => ({ kind: 'source' as const, value: s.value, label: s.label })),
    ...catalog.agents.map((a) => ({ kind: 'agent' as const, value: a, label: a })),
    ...catalog.folders.map((f) => ({ kind: 'folder' as const, value: f, label: f.replace(/\/+$/, '').split('/').pop() || f })),
    ...catalog.sessions.map((x) => ({ kind: 'session' as const, value: x.id, label: x.title || x.id })),
  ];
  const q = query.trim();
  if (q && /[./\\]/.test(q) && !/\s/.test(q)) {
    all.push({ kind: 'file', value: q, label: q.split(/[\\/]/).pop() || q }, { kind: 'folder', value: q, label: q });
  }
  const words = norm(q).split(/\s+/).filter(Boolean);
  const taken = new Set(chosen.map(keyOf));
  const out: ScopeOption[] = [];
  const seen = new Set<string>();
  for (const s of all) {
    const key = keyOf(s);
    if (taken.has(key) || seen.has(key)) continue;
    const hay = norm(`${KIND_LABEL[s.kind]} ${s.label} ${s.value}`);
    if (words.every((w) => hay.includes(w))) {
      seen.add(key);
      out.push({ key, scope: s, group: KIND_LABEL[s.kind] });
    }
    if (out.length >= max) break;
  }
  return out;
}

/** Adds a scope: one period, folder, agent, session and file at a time (a new one replaces the old); sources add up. */
export function addScope(scopes: readonly Scope[], s: Scope): Scope[] {
  const rest = s.kind === 'source' ? scopes.filter((x) => keyOf(x) !== keyOf(s)) : scopes.filter((x) => x.kind !== s.kind);
  return [...rest, s];
}

export function removeScope(scopes: readonly Scope[], s: Pick<Scope, 'kind' | 'value'>): Scope[] {
  return scopes.filter((x) => !(x.kind === s.kind && x.value === s.value));
}

/**
 * What the scopes send to the search: `ax_history` arguments (since, until, agent, fromSession,
 * folder), words added to the query (a file), and the sources to keep (empty is all).
 */
export function scopeArgs(scopes: readonly Scope[]): { args: Record<string, string>; terms: string[]; sources: string[] } {
  const args: Record<string, string> = {};
  const terms: string[] = [];
  const sources: string[] = [];
  for (const s of scopes) {
    if (s.kind === 'period') {
      if (s.since) args.since = s.since;
      if (s.until) args.until = s.until;
    } else if (s.kind === 'agent') args.agent = s.value;
    else if (s.kind === 'session') args.fromSession = s.value;
    else if (s.kind === 'folder') args.folder = s.value;
    else if (s.kind === 'file') terms.push(s.value);
    else sources.push(s.value);
  }
  return { args, terms, sources };
}

/**
 * The "/" being typed in the composer: where it starts and what follows it up to the caret.
 * A "/" counts at the start or after a space, and the text after it holds no line break.
 */
export function slashAt(text: string, caret: number): { start: number; query: string } | null {
  const before = text.slice(0, caret);
  const at = before.lastIndexOf('/');
  if (at < 0 || (at > 0 && !/\s/.test(before[at - 1]!))) return null;
  const query = before.slice(at + 1);
  if (/\n/.test(query) || query.length > 60) return null;
  return { start: at, query };
}

/** The composer's text with the "/query" taken out, once a scope is chosen. */
export function withoutSlash(text: string, at: { start: number; query: string }): string {
  return (text.slice(0, at.start) + text.slice(at.start + 1 + at.query.length)).replace(/ {2,}/g, ' ').replace(/^ /, '');
}
