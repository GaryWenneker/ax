import { useContext, useRef, type ReactNode } from 'react';
import type { Query } from '../store/hooks';
import { EmptyState, Skeleton } from '../ui/Layout';
import { ActiveConnectionContext } from '../activeConnection';
import { useOnce } from '../useOnce';
import { keptViewOf, nextKept, staleNote, type KeptRead, type StateOptions } from '../viewState';
import { UI_LOCALE } from '../locale.ts';

/** A failed or refused call: the server's own words and a way to try again. Never an empty state. */
export function ErrorState({ title, message, onRetry }: { title: string; message: string | null; onRetry?: () => Promise<unknown> }) {
  const once = useOnce();
  return (
    <div className="orch-error" role="alert">
      <strong>{title}</strong>
      <p>{message || 'The call failed and the environment gave no reason.'}</p>
      {onRetry && (
        <button type="button" className="btn btn-secondary btn-sm" disabled={once.busy} aria-busy={once.busy}
          onClick={() => void once.run(onRetry)}>
          {once.busy ? 'Trying again…' : 'Try again'}
        </button>
      )}
    </div>
  );
}

/** The module is off: one panel with the reason and where to turn it on, and no actions. */
export function OffPanel({ message }: { message: string | null }) {
  return (
    <div className="orch-off" role="status">
      <strong>Orchestration is off</strong>
      <p>{message || 'Agent orchestration is off.'} Turn it on under Settings &gt; Optional modules.</p>
    </div>
  );
}

/**
 * Renders a query by its state (SPEC-07 U1, U2): loading, unavailable or
 * failed (with Retry), off, empty, degraded (with the reason above the data)
 * or ready. With `keepLastRead`, a read that fails after a good one keeps that
 * read on screen with an alert that says why and when it was read (review
 * 10-R10 A1), so what is open on it stays; a first read that fails still shows
 * its error. The data keeps one place in the tree in every shown state, so a
 * note that comes or goes never remounts what is under it.
 */
export function QueryView({ query, what, empty, lines = 6, options = {}, keepLastRead = false, children }: {
  query: Query;
  /** What the call reads, for the error title ("the runs"). */
  what: string;
  empty: ReactNode;
  lines?: number;
  options?: StateOptions;
  /** Keep the last good read while a later read fails (for views read again on a timer). */
  keepLastRead?: boolean;
  children: (data: unknown) => ReactNode;
}) {
  const kept = useRef<KeptRead | null>(null);
  kept.current = keepLastRead ? nextKept(kept.current, query) : null;
  const { view, data, stale } = keptViewOf(query, kept.current, options);
  // No connection names the environment it could not reach (SPEC-07 error cases).
  const environment = useContext(ActiveConnectionContext)?.name || 'The environment';
  switch (view.state) {
    case 'loading':
      return <Skeleton lines={lines} />;
    case 'unavailable':
      return <ErrorState title={`${environment} could not be reached for ${what}`} message={view.message} onRetry={query.refetch} />;
    case 'failed':
      return <ErrorState title={`${what[0]?.toUpperCase() ?? ''}${what.slice(1)} could not be read`} message={view.message} onRetry={query.refetch} />;
    case 'disabled':
      return <OffPanel message={view.message} />;
    case 'empty':
      return typeof empty === 'string' ? (empty ? <EmptyState title={empty} compact /> : null) : <>{empty}</>;
    default:
      return (
        <>
          {stale ? <p className="orch-degraded" role="alert" data-field="stale-read">{staleNote(what, stale.message, new Date(stale.at).toLocaleTimeString(UI_LOCALE))}</p> : null}
          {view.state === 'degraded' ? <p className="orch-degraded" role="status">{view.message}</p> : null}
          {children(data)}
        </>
      );
  }
}
