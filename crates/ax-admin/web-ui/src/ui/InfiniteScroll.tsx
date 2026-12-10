import { useCallback, useEffect, useRef, useState } from 'react';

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
