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
