import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';

/**
 * The end of a list that grows while it is scrolled: when it comes into view and
 * there is more, `onMore` runs. It is also a button, so the keyboard and a reader
 * reach the next rows without scrolling. A failed read stays visible with a retry;
 * it is never shown as the end of the list.
 */
export function ScrollEnd({ more, loading = false, error = null, onMore, what, className = '', auto = true }: {
  /** There are rows that are not shown yet. */
  more: boolean;
  loading?: boolean;
  error?: string | null;
  onMore: () => void;
  /** What the rows are called, plural: "calls". */
  what: string;
  className?: string;
  /** False: more rows come only when the button is pressed. */
  auto?: boolean;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const run = useRef(onMore);
  run.current = onMore;
  const wanted = auto && more && !loading && error === null;
  useEffect(() => {
    const node = ref.current;
    if (!node || !wanted || typeof IntersectionObserver === 'undefined') return undefined;
    // Observing again after each load asks anew: a list shorter than its view keeps growing until it fills it.
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((entry) => entry.isIntersecting)) run.current();
    });
    observer.observe(node);
    return () => observer.disconnect();
  });
  if (!more && !loading && error === null) return null;
  return (
    <div ref={ref} className={`scroll-end${className ? ` ${className}` : ''}`} data-testid="scroll-end" aria-busy={loading}>
      {error !== null ? (
        <>
          <span className="scroll-end-error" role="alert">More {what} could not be read: {error}</span>
          <button type="button" className="btn btn-secondary btn-sm" onClick={onMore}>Try again</button>
        </>
      ) : loading ? (
        <span className="hint"><span className="spinner" /> Loading more {what}…</span>
      ) : (
        <button type="button" className="btn btn-subtle btn-sm" onClick={onMore}>Show more {what}</button>
      )}
    </div>
  );
}

export interface MorePage<Row, Cursor> {
  rows: Row[];
  /** Where the page after this one starts; null at the end. */
  next: Cursor | null;
}

/**
 * The pages after a list's first one, read one at a time with the cursor of the
 * page before and kept together. `key` names the list (its filters): another key
 * drops the pages read so far. `firstNext` is the cursor the first page gave.
 */
export function useMorePages<Row, Cursor>(key: string, firstNext: Cursor | null, load: (cursor: Cursor) => Promise<MorePage<Row, Cursor>>) {
  type State = { key: string; rows: Row[]; next: Cursor | null; started: boolean; loading: boolean; error: string | null };
  const fresh = (): State => ({ key, rows: [], next: null, started: false, loading: false, error: null });
  const [state, setState] = useState<State>(fresh);
  const current = state.key === key ? state : fresh();
  const next = current.started ? current.next : firstNext;
  const reader = useRef(load);
  reader.current = load;
  const busy = useRef('');
  const loadMore = useCallback(() => {
    if (next === null || busy.current === key) return;
    busy.current = key;
    setState((old) => ({ ...(old.key === key ? old : { key, rows: [], next: null, started: false, error: null }), loading: true, error: null }));
    reader.current(next).then((page) => {
      setState((old) => (old.key !== key ? old : { key, rows: [...old.rows, ...page.rows], next: page.next, started: true, loading: false, error: null }));
    }).catch((e: unknown) => {
      // The cursor is kept, so the same page can be asked again.
      setState((old) => (old.key !== key ? old : { ...old, next, started: true, loading: false, error: e instanceof Error ? e.message : 'The environment could not be reached' }));
    }).finally(() => { if (busy.current === key) busy.current = ''; });
  }, [key, next]);
  const reset = useCallback(() => setState({ key, rows: [], next: null, started: false, loading: false, error: null }), [key]);
  return { rows: current.rows, more: next !== null, loading: current.loading, error: current.error, loadMore, reset };
}

/** Rows a growing list adds each time its end comes into view. */
export const GROW_STEP = 50;

/**
 * A list held in memory that grows while it is scrolled: the first `step` rows,
 * then `step` more each time its end comes into view or its button is pressed.
 * Every list in AX Admin goes through this, `DataTable`, or `useMorePages`
 * (.agents/rules/ax-admin-infinite-scroll.mdc; `infiniteScroll.test.ts` checks it).
 * A list that gets shorter (a filter) starts again at one step.
 */
export function useGrowing<T>(items: readonly T[] | null | undefined, what: string, step = GROW_STEP) {
  const list = items ?? [];
  const [wanted, setWanted] = useState(step);
  const total = list.length;
  const last = useRef(total);
  useEffect(() => {
    if (total < last.current) setWanted(step);
    last.current = total;
  }, [total, step]);
  const grown = total > wanted ? list.slice(0, wanted) : list;
  const end = <ScrollEnd what={what} more={total > wanted} onMore={() => setWanted((w) => w + step)} />;
  return { grown: grown as T[], total, more: total > wanted, end };
}

/**
 * `useGrowing` where a hook cannot go, such as a list inside a row of another
 * list: `children` renders the rows shown so far, and the end of the list follows.
 */
export function Growing<T>({ items, what, step = GROW_STEP, children }: {
  items: readonly T[] | null | undefined;
  what: string;
  step?: number;
  children: (grown: T[]) => ReactNode;
}) {
  const grow = useGrowing(items, what, step);
  return <>{children(grow.grown)}{grow.end}</>;
}
