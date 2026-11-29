import { useCallback, useMemo } from 'react';
import { sessionListFrom } from './memoryModel';
import type { PageId } from './pages';
import { SESSIONS_LIST_ARGS, handVaultSession, sessionLabel, sessionTitles } from './sessionLinkModel';
import { useNavigation, useQuery } from './store/hooks';

const NO_TITLES: ReadonlyMap<string, string> = new Map();

function storage(): Storage | null {
  try {
    return window.sessionStorage;
  } catch {
    return null;
  }
}

export interface SessionLinks {
  /** The Sessions page is there, so a session can be opened. */
  canSession: boolean;
  /** The Vault is there. */
  canVault: boolean;
  /** The Call log is there. */
  canLog: boolean;
  /** The name of a session: its title when the list knows it, else its short id. */
  label: (session: string) => string;
  /** Opens the session on the Sessions page. */
  toSession: (session: string) => void;
  /** Opens one memory in the Vault. */
  toMemory: (memory: string) => void;
  /** Opens the Vault with only the memories of this session. */
  toVault: (session: string) => void;
  /** Opens the Call log with only the calls of this session. */
  toLog: (session: string) => void;
}

/**
 * The jumps between the Vault, the Sessions page and the Call log. `pages` are
 * the pages this connection shows; a jump to a page that is not shown is off.
 * `titles` asks for the session list so sessions show their title; a page that
 * only links leaves it off.
 */
export function useSessionLinks(pages: readonly PageId[], options: { titles?: boolean } = {}): SessionLinks {
  const nav = useNavigation();
  const canSession = pages.includes('memory-sessions');
  const canVault = pages.includes('memory-vault');
  const canLog = pages.includes('activity-logs');
  const wantTitles = options.titles !== false && canSession;
  const list = useQuery('ax_sessions', wantTitles ? SESSIONS_LIST_ARGS : null, { maxAgeMs: 60_000 });
  const titles = useMemo(() => (list.result && !list.result.isError ? sessionTitles(sessionListFrom(list.result.structuredContent).sessions) : NO_TITLES), [list.result]);
  const go = nav.go;
  const label = useCallback((session: string) => sessionLabel(session, titles), [titles]);
  const toSession = useCallback((session: string) => go('memory-sessions', session), [go]);
  const toLog = useCallback((session: string) => go('activity-logs', session), [go]);
  const toMemory = useCallback((memory: string) => go('memory-vault', memory), [go]);
  const toVault = useCallback((session: string) => {
    handVaultSession(storage(), session);
    // The Vault reads the handed session when the address changes; a jump from the Vault itself does not change it.
    go('memory-vault');
    window.dispatchEvent(new Event('ax-admin:vault-session'));
  }, [go]);
  return useMemo(() => ({ canSession, canVault, canLog, label, toSession, toMemory, toVault, toLog }), [canSession, canVault, canLog, label, toSession, toMemory, toVault, toLog]);
}
