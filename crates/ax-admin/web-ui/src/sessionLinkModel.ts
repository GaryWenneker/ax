// How the Vault, the Sessions page and the Call log point at each other. The
// link between the three is the session id: a memory keeps the session it was
// stored in, a call keeps the session it belongs to.

import { sessionTitle, type SessionSummary } from './memoryModel.ts';

/** The first page of sessions, as the Sessions page asks for it, so both share one answer. */
export const SESSIONS_LIST_ARGS = { action: 'list', limit: 50, offset: 0 } as const;

const SHORT_ID = 10;

/** A session id short enough for a table cell; the full id belongs in a tooltip. */
export function shortSessionId(id: string): string {
  return id.length > SHORT_ID + 2 ? `${id.slice(0, SHORT_ID)}…` : id;
}

/** What each known session is listed under, by id. */
export function sessionTitles(sessions: readonly SessionSummary[]): ReadonlyMap<string, string> {
  return new Map(sessions.map((s) => [s.id, sessionTitle(s)]));
}

/** The name a session is shown under elsewhere: its title when known, else its short id. */
export function sessionLabel(id: string, titles: ReadonlyMap<string, string>): string {
  return titles.get(id) || shortSessionId(id);
}

/** The label cut to `max` characters, for a narrow cell. */
export function clipLabel(label: string, max = 28): string {
  return label.length > max ? `${label.slice(0, max - 1).trimEnd()}…` : label;
}

/**
 * The calls of one session out of a call-log answer. An environment that does
 * not know the `fromSession` filter answers with every call, so the rows are
 * checked here as well.
 */
export function callsOfSession<T extends { sessionId: string | null }>(entries: readonly T[], session: string): T[] {
  return entries.filter((e) => e.sessionId === session);
}

/** True when the answer holds calls and none of them carries a session: the environment does not record it. */
export function sessionsUnknown(entries: readonly { sessionId: string | null }[]): boolean {
  return entries.length > 0 && entries.every((e) => e.sessionId === null);
}

// ---------- Handing a session over to the Vault ----------

// The Vault keeps the open memory in its address, so the session to filter on
// travels beside it: written before the jump, read once on arrival.
const VAULT_SESSION_KEY = 'ax-admin:vault-session';

type Storage = Pick<globalThis.Storage, 'getItem' | 'setItem' | 'removeItem'>;

/** Asks the Vault to show only the memories of this session. */
export function handVaultSession(storage: Storage | null, session: string): void {
  try {
    storage?.setItem(VAULT_SESSION_KEY, session);
  } catch {
    // Blocked storage: the Vault opens without the filter.
  }
}

/** The session the Vault was asked to show, once; empty when none. */
export function takeVaultSession(storage: Storage | null): string {
  try {
    const session = storage?.getItem(VAULT_SESSION_KEY) ?? '';
    storage?.removeItem(VAULT_SESSION_KEY);
    return session;
  } catch {
    return '';
  }
}

// ---------- A session's name, wherever its id is shown ----------

/** A first line cut to one readable label. */
function oneLine(text: string, max = 90): string {
  const line = text.replace(/\s+/g, ' ').trim();
  return line.length > max ? `${line.slice(0, max - 1).trimEnd()}…` : line;
}

/**
 * The real name of a session: its objective, its title, else its first request.
 * Null when it has none of those (a generated "claude session" label is no name).
 * A title that is a client wrapper (`<command-name>…`) names nothing.
 */
export function realSessionName(s: { objective?: string | null; title?: string | null; firstRequest?: string | null }): string | null {
  for (const candidate of [s.objective, s.title, s.firstRequest]) {
    const line = oneLine(candidate ?? '');
    if (line && !line.startsWith('<')) return line;
  }
  return null;
}

/** The real names of the listed sessions, by id; a session without one is left out. */
export function listedSessionNames(sessions: readonly { id: string; objective?: string | null; title?: string | null }[]): ReadonlyMap<string, string> {
  const names = new Map<string, string>();
  for (const s of sessions) {
    const name = realSessionName(s);
    if (name) names.set(s.id, name);
  }
  return names;
}

export interface ResolvedSessionName {
  /** What the link says. */
  name: string;
  /** False while the link shows the short id because no name is known (yet). */
  named: boolean;
}

/**
 * The name a session link shows, best first: the session list's name, a name the
 * page already holds (`hint`, such as a History chat's title), the name looked up
 * for this id, else the short id.
 */
export function resolveSessionName(id: string, sources: { listed?: ReadonlyMap<string, string>; hint?: string | null | undefined; fetched?: string | null | undefined }): ResolvedSessionName {
  const listed = sources.listed?.get(id);
  if (listed) return { name: listed, named: true };
  const hint = realSessionName({ title: sources.hint ?? null });
  if (hint) return { name: hint, named: true };
  const fetched = realSessionName({ title: sources.fetched ?? null });
  if (fetched) return { name: fetched, named: true };
  return { name: shortSessionId(id), named: false };
}

/** True when the id still needs a lookup: no list name and no hint, and not looked up yet. */
export function needsSessionLookup(id: string, sources: { listed?: ReadonlyMap<string, string>; hint?: string | null | undefined }, looked: ReadonlySet<string>): boolean {
  if (!id || looked.has(id)) return false;
  return !sources.listed?.get(id) && !realSessionName({ title: sources.hint ?? null });
}
