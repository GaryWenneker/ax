// SPEC-07 U1-U3: what a view shows for a query, and actions that run once.
//
// The store keeps a refused tool call (`isError`) as a result, so that pages
// can read its text; a call that got no answer at all sets `error`. A view
// that looks only at `error` shows a refusal as an empty list. `stateOf`
// reads both, so a failed request is never an empty result.
import type { Result } from './store/queryStore';

export interface QueryLike {
  result: Result | null;
  error: string | null;
  loading: boolean;
}

/** The seven application states (SPEC-07 U2). */
export type AppState = 'loading' | 'empty' | 'disabled' | 'unavailable' | 'degraded' | 'failed' | 'ready';

export interface ViewState {
  state: AppState;
  /** What to tell the person: the server's text, or why the view is degraded. */
  message: string | null;
}

const REFUSED = 'The environment refused the call and gave no reason.';

/** The failure of a query: no answer at all, or a refusal. Null when it did not fail. */
export function failureOf(query: QueryLike): string | null {
  if (query.error) return query.error;
  if (query.result?.isError) return query.result.text.trim() || REFUSED;
  return null;
}

/** The server's reason is a fragment ("agent orchestration is off on this machine"); the panel shows a sentence. */
function sentence(text: string): string {
  const trimmed = text.trim();
  if (!trimmed) return '';
  const capital = trimmed[0]!.toUpperCase() + trimmed.slice(1);
  return /[.!?]$/.test(capital) ? capital : `${capital}.`;
}

function record(value: unknown): Record<string, unknown> | null {
  return value && typeof value === 'object' && !Array.isArray(value) ? (value as Record<string, unknown>) : null;
}

/** True when the answer says the module is off (the server's off answer, or a stored project read while off). */
function moduleOff(data: Record<string, unknown> | null): boolean {
  if (!data) return false;
  if (data.empty === true) return true;
  return record(data.module)?.enabled === false;
}

export interface StateOptions {
  /** True when the answer holds nothing to show. */
  isEmpty?: (data: unknown) => boolean;
  /** A reason the view is degraded (for example, no service holds the lease), or null. */
  degraded?: (data: unknown) => string | null;
}

/**
 * The state of a view. The order matters: no answer, a refusal, the module
 * off, nothing to show, then degraded or ready. A refresh in flight keeps the
 * state of the result on screen.
 */
export function stateOf(query: QueryLike, options: StateOptions): ViewState {
  if (query.error) return { state: 'unavailable', message: query.error };
  if (query.result?.isError) return { state: 'failed', message: failureOf(query) };
  if (!query.result) return { state: 'loading', message: null };
  const data = query.result.structuredContent ?? null;
  const fields = record(data);
  if (moduleOff(fields)) {
    // The off answer's text says why; a stored read's text is only its summary, so its module says why.
    const reason = record(fields?.module)?.reason;
    // The panel adds how to turn it on, so the server's own "turn it on" is not repeated.
    const why = typeof reason === 'string' ? sentence(reason) : '';
    const message = fields?.empty === true ? `${why || 'Agent orchestration is off.'} Nothing is stored for it in this project.` : why;
    return { state: 'disabled', message: message || 'Agent orchestration is off.' };
  }
  if (options.isEmpty?.(data)) return { state: 'empty', message: null };
  const warning = typeof fields?.warning === 'string' && fields.warning.trim() ? fields.warning.trim() : null;
  const degraded = warning ?? options.degraded?.(data) ?? null;
  if (degraded) return { state: 'degraded', message: degraded };
  return { state: 'ready', message: null };
}

/** The last good read of a query and when it was received (ms since epoch). */
export interface KeptRead {
  result: Result;
  at: number;
}

/**
 * Review 10-R10 A1: the read to keep. A good result replaces the kept one (the same result keeps
 * its time); a refusal or no answer keeps what was read before. `query.at` is when the store got
 * the result. Review 10-R11 A1: a result whose time is unknown (`at` 0: restored from the snapshot
 * after a reload, or marked old by `invalidate()`) is never kept, so a failed first read after it
 * shows the error and Try again, not old data stamped with the time it was seen.
 */
export function nextKept(previous: KeptRead | null, query: QueryLike & { at: number }): KeptRead | null {
  const result = query.result;
  if (!result || result.isError) return previous;
  if (previous && previous.result === result) return previous;
  if (!(query.at > 0)) return previous;
  return { result, at: query.at };
}

export interface KeptView {
  view: ViewState;
  /** The data to show: the kept read's while a later read fails. */
  data: unknown;
  /** Why the shown read is the last good one and when it was read, or null when it is current. */
  stale: { message: string; at: number } | null;
}

/**
 * Review 10-R10 A1: a poll that fails after a good read keeps that read on screen, so what is
 * open on it (a question, a typed reason, a drawer) stays; `stale` says why it is the last read.
 * A first read that fails, or a kept read that was empty or off, shows the failure as before.
 */
export function keptViewOf(query: QueryLike, kept: KeptRead | null, options: StateOptions): KeptView {
  const failure = failureOf(query);
  if (failure && kept) {
    const view = stateOf({ result: kept.result, error: null, loading: false }, options);
    if (view.state === 'ready' || view.state === 'degraded') {
      return { view, data: kept.result.structuredContent ?? null, stale: { message: failure, at: kept.at } };
    }
  }
  return { view: stateOf(query, options), data: query.result?.structuredContent ?? null, stale: null };
}

/** The alert over a kept read: what could not be read again, why, and the time of the read shown. */
export function staleNote(what: string, failure: string, time: string): string {
  const reason = failure.trim().replace(/[.\s]+$/, '');
  return `${what[0]?.toUpperCase() ?? ''}${what.slice(1)} could not be read again: ${reason}. This is the last read, from ${time}.`;
}

/**
 * The last of several calls whose answers replace one another (review 10-R4 A3): each `begin`
 * supersedes the calls before it, and `drop` makes every call in flight stale, as an edit does
 * to a check of the canvas it changed. An answer is used only while `current(token)` holds.
 */
export interface Latest {
  begin(): number;
  end(token: number): void;
  drop(): void;
  current(token: number): boolean;
  busy(): boolean;
  subscribe(listener: () => void): () => void;
}

export function createLatest(): Latest {
  let last = 0;
  let running: number | null = null;
  const listeners = new Set<() => void>();
  const emit = () => { for (const listener of [...listeners]) listener(); };
  return {
    begin() {
      last += 1;
      running = last;
      emit();
      return last;
    },
    end(token) {
      if (running !== token) return;
      running = null;
      emit();
    },
    drop() {
      last += 1;
      if (running === null) return;
      running = null;
      emit();
    },
    current: (token) => token === last,
    busy: () => running !== null,
    subscribe(listener) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
  };
}

/** A gate that lets one call through at a time; a call made while one runs is ignored. */
export interface Once {
  run<T>(action: () => Promise<T>): Promise<T | undefined>;
  busy(): boolean;
  subscribe(listener: () => void): () => void;
}

export function createOnce(): Once {
  let running = false;
  const listeners = new Set<() => void>();
  const emit = () => { for (const listener of [...listeners]) listener(); };
  return {
    async run<T>(action: () => Promise<T>): Promise<T | undefined> {
      if (running) return undefined;
      running = true;
      emit();
      try {
        return await action();
      } finally {
        running = false;
        emit();
      }
    },
    busy: () => running,
    subscribe(listener) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
  };
}
