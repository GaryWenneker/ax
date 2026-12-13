import { createContext, useCallback, useContext, useEffect, useMemo, useState, useSyncExternalStore } from 'react';
import { queryKey, type Entry, type QueryStore, type Result } from './queryStore';
import { modeAllows, type Mode, type PageId } from '../pages';

export const StoreContext = createContext<QueryStore | null>(null);

export function useStore(): QueryStore {
  const store = useContext(StoreContext);
  if (!store) throw new Error('No data store for this environment');
  return store;
}

export interface Query {
  result: Result | null;
  error: string | null;
  /** First load: nothing to show yet. */
  loading: boolean;
  /** A newer copy is loading while the old one is shown. */
  refreshing: boolean;
  at: number;
  refetch: () => Promise<Result | null>;
}

/**
 * Reads a tool result from the environment's cache and loads it when it is
 * missing or older than `maxAgeMs`. `refreshMs` reloads it on an interval
 * while the page is visible. `args === null` means "not yet" (no call).
 */
/**
 * Every read on screen stays live: without its own `refreshMs` a query is read again every
 * `LIVE_REFRESH_MS` while its page is the visible one and the window is in front, so the page shows
 * changes as they happen (ui/liveChanges marks them). Tools that compute something heavy or answer a
 * question the user typed are not repeated on their own; `refreshMs: 0` turns it off for one query.
 */
export const LIVE_REFRESH_MS = 20_000;
const NOT_LIVE = /^ax_(answer|ask|report|insights|explore|context|index|sync|neural_|impact|path|cycles|ship|guard|preflight|search|node|callers|callees|affected|diagnostics|optimization_advice|tool_economics|lsp|policy_capture|remember|durable|expand|stash)/;

export function liveRefreshMs(tool: string, refreshMs: number | undefined): number {
  if (refreshMs !== undefined) return refreshMs;
  return NOT_LIVE.test(tool) ? 0 : LIVE_REFRESH_MS;
}

export function useQuery(tool: string, args: Record<string, unknown> | null, opts: { maxAgeMs?: number; refreshMs?: number; enabled?: boolean } = {}): Query {
  const store = useStore();
  const nav = useContext(NavigationContext);
  /** A page kept mounted in the background does not read again; it catches up when shown. */
  const pageActive = nav ? nav.active : true;
  const refreshMs = pageActive ? liveRefreshMs(tool, opts.refreshMs) : 0;
  const enabled = opts.enabled !== false && args !== null;
  const key = args === null ? '' : queryKey(tool, args);
  const entry = useSyncExternalStore(
    useCallback((listener) => (key ? store.subscribe(key, listener) : () => {}), [store, key]),
    () => (key ? store.get(key) : NONE),
  );
  const argsRef = useMemo(() => args, [key]); // eslint-disable-line react-hooks/exhaustive-deps
  const maxAgeMs = opts.maxAgeMs;

  useEffect(() => {
    if (!enabled || !argsRef) return;
    // Also when the page comes back into view: a read older than its age limit is read again.
    if (!pageActive) return;
    void store.fetch(tool, argsRef, maxAgeMs === undefined ? {} : { maxAgeMs }).catch(() => {});
  }, [store, tool, argsRef, enabled, maxAgeMs, pageActive]);

  useEffect(() => {
    if (!enabled || !argsRef || !refreshMs) return undefined;
    const timer = window.setInterval(() => {
      if (document.visibilityState === 'visible') void store.fetch(tool, argsRef, { force: true }).catch(() => {});
    }, refreshMs);
    return () => window.clearInterval(timer);
  }, [store, tool, argsRef, enabled, refreshMs]);

  const refetch = useCallback(
    () => (argsRef ? store.fetch(tool, argsRef, { force: true }).catch(() => null) : Promise.resolve(null)),
    [store, tool, argsRef],
  );
  return {
    result: entry.result,
    error: entry.error,
    loading: entry.loading && !entry.result,
    refreshing: entry.loading && entry.result !== null,
    at: entry.at,
    refetch,
  };
}

const NONE: Entry = { result: null, error: null, at: 0, loading: false };

/** True while any call of this environment is in flight. */
export function useStoreBusy(): boolean {
  const store = useStore();
  return useSyncExternalStore(useCallback((l) => store.subscribeAll(l), [store]), () => store.busy());
}

// ---------- Remembered UI state ----------

/** Per-connection namespace for remembered UI state; set by the shell. */
export const UiNamespaceContext = createContext('ax-admin');

function readStored<T>(key: string, fallback: T): T {
  try {
    const raw = window.localStorage.getItem(key);
    return raw === null ? fallback : (JSON.parse(raw) as T);
  } catch {
    return fallback;
  }
}

/**
 * State that is remembered for this connection across page changes, reloads
 * and restarts (filters, selection, tabs). Never use it for secrets.
 */
export function usePersistentState<T>(name: string, initial: T): [T, (value: T | ((old: T) => T)) => void] {
  const namespace = useContext(UiNamespaceContext);
  const key = `${namespace}:${name}`;
  const [value, setValue] = useState<T>(() => readStored(key, initial));
  const set = useCallback((next: T | ((old: T) => T)) => {
    setValue((old) => {
      const resolved = typeof next === 'function' ? (next as (o: T) => T)(old) : next;
      try {
        window.localStorage.setItem(key, JSON.stringify(resolved));
      } catch {
        // Blocked storage: the value still holds for this session.
      }
      return resolved;
    });
  }, [key]);
  return [value, set];
}

// ---------- Navigation ----------

export interface Navigation {
  page: PageId;
  item: string | null;
  go: (page: PageId, item?: string | null) => void;
  /** Changes the item of the current page without a page transition. */
  setItem: (item: string | null) => void;
  /** Like setItem, but the change is not a step in the browser history: Back still leaves the page. */
  replaceItem: (item: string | null) => void;
  /** This page is the visible one. Pages stay mounted while hidden. */
  active: boolean;
}

export const NavigationContext = createContext<Navigation | null>(null);

export function useNavigation(): Navigation {
  const nav = useContext(NavigationContext);
  if (!nav) throw new Error('No navigation');
  return nav;
}

// ---------- Toasts ----------

export interface Toast {
  id: number;
  kind: 'ok' | 'err' | 'warn';
  text: string;
}

export const ToastContext = createContext<(kind: Toast['kind'], text: string) => void>(() => {});

export function useToast() {
  return useContext(ToastContext);
}

// ---------- Experience mode ----------

export interface ModeState {
  mode: Mode;
  setMode: (mode: Mode) => void;
}

export const ModeContext = createContext<ModeState>({ mode: 'pro', setMode: () => {} });

export function useMode(): ModeState {
  return useContext(ModeContext);
}

/** True when the chosen mode shows something that needs `needed`. */
export function useModeAllows(needed: Mode): boolean {
  return modeAllows(useContext(ModeContext).mode, needed);
}
