// One cache of tool results per connection. Pages read from it, so a page
// that was visited before shows its data at once while a fresh copy loads
// (stale-while-revalidate). Identical calls in flight are shared, changes made
// here can be shown before the server confirms them (optimistic) and rolled
// back, and a small snapshot survives a restart through browser storage.

export interface Result {
  text: string;
  structuredContent: unknown;
  isError: boolean;
}

export interface Entry {
  result: Result | null;
  error: string | null;
  /** When `result` was received (ms since epoch), 0 when never. */
  at: number;
  loading: boolean;
}

export type Fetcher = (tool: string, args: Record<string, unknown>) => Promise<Result>;

/** The browser storage the snapshot uses; absent or failing storage is fine. */
export interface SnapshotStorage {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

const EMPTY: Entry = { result: null, error: null, at: 0, loading: false };
const SNAPSHOT_ENTRIES = 40;
const SNAPSHOT_ENTRY_BYTES = 96 * 1024;

/** A stable key: argument order does not matter, undefined values are left out. */
export function queryKey(tool: string, args: Record<string, unknown> = {}): string {
  const sorted = (value: unknown): unknown => {
    if (Array.isArray(value)) return value.map(sorted);
    if (value && typeof value === 'object') {
      return Object.fromEntries(
        Object.entries(value as Record<string, unknown>)
          .filter(([, v]) => v !== undefined)
          .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
          .map(([k, v]) => [k, sorted(v)]),
      );
    }
    return value;
  };
  return `${tool}\u0000${JSON.stringify(sorted(args))}`;
}

export function toolOfKey(key: string): string {
  return key.slice(0, key.indexOf('\u0000'));
}

export class QueryStore {
  private entries = new Map<string, Entry>();
  private inflight = new Map<string, Promise<Result>>();
  /** Queries a live change reached while they were already loading: each runs once more when its call ends. */
  private refetchAfter = new Set<string>();
  private args = new Map<string, Record<string, unknown>>();
  private listeners = new Map<string, Set<() => void>>();
  private anyListeners = new Set<() => void>();
  private generation = new Map<string, number>();
  private readonly fetcher: Fetcher;
  private readonly storage: SnapshotStorage | null;
  private readonly snapshotKey: string;

  constructor(fetcher: Fetcher, storage: SnapshotStorage | null = null, snapshotKey = '') {
    this.fetcher = fetcher;
    this.storage = storage;
    this.snapshotKey = snapshotKey;
    this.restore();
  }

  get(key: string): Entry {
    return this.entries.get(key) ?? EMPTY;
  }

  subscribe(key: string, listener: () => void): () => void {
    let set = this.listeners.get(key);
    if (!set) this.listeners.set(key, (set = new Set()));
    set.add(listener);
    return () => {
      set?.delete(listener);
      if (set?.size === 0) this.listeners.delete(key);
    };
  }

  /** Called on every change, e.g. for a "refreshing" indicator. */
  subscribeAll(listener: () => void): () => void {
    this.anyListeners.add(listener);
    return () => { this.anyListeners.delete(listener); };
  }

  /** True while any call is in flight. */
  busy(): boolean {
    return this.inflight.size > 0;
  }

  /**
   * Loads a result. Without `force`, a result younger than `maxAgeMs` is kept
   * and nothing is fetched; a call already in flight is shared. With `fresh`, the
   * answer must be read after this call: a call already in flight may have been
   * answered before a change just made, so it is not joined, and its answer is
   * dropped for the new one (fix batch 11: a deleted row stayed listed).
   */
  async fetch(tool: string, args: Record<string, unknown> = {}, opts: { force?: boolean; fresh?: boolean; maxAgeMs?: number } = {}): Promise<Result | null> {
    const key = queryKey(tool, args);
    this.args.set(key, args);
    const current = this.get(key);
    if (!opts.force && current.result && Date.now() - current.at < (opts.maxAgeMs ?? 30_000)) return current.result;
    const running = this.inflight.get(key);
    if (running && !opts.fresh) return running.catch(() => null);
    const generation = (this.generation.get(key) ?? 0) + 1;
    this.generation.set(key, generation);
    this.update(key, { ...current, loading: true });
    const call = this.fetcher(tool, args);
    this.inflight.set(key, call);
    this.emitAll();
    try {
      const result = await call;
      // An optimistic change or a newer call made after this one started wins.
      if (this.generation.get(key) === generation) {
        this.update(key, { result, error: null, at: Date.now(), loading: false });
        this.persist();
      }
      return result;
    } catch (e) {
      if (this.generation.get(key) === generation) {
        this.update(key, { ...this.get(key), error: e instanceof Error ? e.message : 'The call failed', loading: false });
      }
      throw e;
    } finally {
      if (this.inflight.get(key) === call) {
        this.inflight.delete(key);
        if (this.refetchAfter.delete(key) && this.listeners.has(key)) void this.fetch(tool, args, { force: true }).catch(() => {});
      }
      this.emitAll();
    }
  }

  /**
   * Shows `change(result)` at once. Returns a function that puts the previous
   * value back, for when the server refuses the change.
   */
  optimistic(tool: string, args: Record<string, unknown>, change: (result: Result) => Result): () => void {
    const key = queryKey(tool, args);
    const before = this.get(key);
    if (!before.result) return () => {};
    this.generation.set(key, (this.generation.get(key) ?? 0) + 1);
    this.update(key, { ...before, result: change(before.result) });
    return () => {
      this.generation.set(key, (this.generation.get(key) ?? 0) + 1);
      this.update(key, before);
    };
  }

  /**
   * Marks the results of these tools old and reloads the ones on screen. Called
   * after a change, so each reload is a new read (`fresh`), never one in flight.
   */
  invalidate(tools: readonly string[]): void {
    for (const key of [...this.entries.keys()]) {
      if (!tools.includes(toolOfKey(key))) continue;
      const entry = this.get(key);
      this.entries.set(key, { ...entry, at: 0 });
      const args = this.args.get(key);
      if (args && this.listeners.has(key)) void this.fetch(toolOfKey(key), args, { force: true, fresh: true }).catch(() => {});
    }
  }

  /**
   * Reads again the queries on screen whose tool `follows` says changed (the live feed). Results
   * not on screen are only marked old, so they are read when next shown. A read already under way is
   * left to finish, and one more follows it, so the last change is never missed.
   */
  refreshLive(follows: (tool: string) => boolean): void {
    for (const key of [...this.entries.keys()]) {
      const tool = toolOfKey(key);
      if (!follows(tool)) continue;
      const entry = this.get(key);
      this.entries.set(key, { ...entry, at: 0 });
      const args = this.args.get(key);
      if (!args || !this.listeners.has(key)) continue;
      // A call already under way may have read before the change: run it once more when it
      // ends, instead of a second call beside it. A burst of changes costs one call more, not one each.
      if (this.inflight.has(key)) this.refetchAfter.add(key);
      else void this.fetch(tool, args, { force: true, fresh: true }).catch(() => {});
    }
  }

  /** Every cached result of one tool, newest first (for search across pages). */
  resultsOf(tool: string): Result[] {
    return [...this.entries.entries()]
      .filter(([key, entry]) => toolOfKey(key) === tool && entry.result && !entry.result.isError)
      .sort(([, a], [, b]) => b.at - a.at)
      .map(([, entry]) => entry.result as Result);
  }

  /** Forgets everything, also the snapshot (a removed connection). */
  clear(): void {
    this.entries.clear();
    this.args.clear();
    try {
      this.storage?.removeItem(this.snapshotKey);
    } catch {
      // Storage may be unavailable; nothing to clear then.
    }
    for (const set of this.listeners.values()) for (const l of set) l();
    this.emitAll();
  }

  private update(key: string, entry: Entry): void {
    this.entries.set(key, entry);
    const set = this.listeners.get(key);
    if (set) for (const listener of [...set]) listener();
  }

  private emitAll(): void {
    for (const listener of [...this.anyListeners]) listener();
  }

  private persist(): void {
    if (!this.storage || !this.snapshotKey) return;
    const rows = [...this.entries.entries()]
      .filter(([, e]) => e.result && !e.result.isError)
      .sort(([, a], [, b]) => b.at - a.at)
      .map(([key, e]) => ({ key, args: this.args.get(key) ?? {}, result: e.result, at: e.at }))
      .filter((row) => JSON.stringify(row).length <= SNAPSHOT_ENTRY_BYTES)
      .slice(0, SNAPSHOT_ENTRIES);
    try {
      this.storage.setItem(this.snapshotKey, JSON.stringify({ v: 1, rows }));
    } catch {
      // Full or blocked storage: the cache still works for this session.
    }
  }

  private restore(): void {
    if (!this.storage || !this.snapshotKey) return;
    let raw: string | null = null;
    try {
      raw = this.storage.getItem(this.snapshotKey);
    } catch {
      return;
    }
    if (!raw) return;
    try {
      const parsed = JSON.parse(raw) as { v?: number; rows?: unknown };
      if (parsed.v !== 1 || !Array.isArray(parsed.rows)) return;
      for (const row of parsed.rows as { key?: unknown; args?: unknown; result?: unknown; at?: unknown }[]) {
        const result = row.result as Result | undefined;
        if (typeof row.key !== 'string' || !result || typeof result.text !== 'string' || typeof row.at !== 'number') continue;
        // Restored results count as old: they show at once and reload when used.
        this.entries.set(row.key, { result, error: null, at: 0, loading: false });
        if (row.args && typeof row.args === 'object') this.args.set(row.key, row.args as Record<string, unknown>);
      }
    } catch {
      // A damaged snapshot is ignored.
    }
  }
}
