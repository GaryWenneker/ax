import { useEffect, useRef } from 'react';
import { fetchRecentGraph } from './graphApi';

/**
 * Stand-in for the Command Center change feed (`useLive('graph', …)`), which
 * pushed a `graph` change once a second when the index changed. The remote admin
 * has no push channel, so this asks `ax_graph` for nodes created since the last
 * look; only when there are any does it call `reload` (the page's live merge).
 * The server answers from a fingerprint check, so an unchanged index costs one
 * small query.
 */
export const LIVE_POLL_MS = 4000;

export function useLive(_topic: 'graph', reload: () => void, paused = false): void {
  const reloadRef = useRef(reload);
  reloadRef.current = reload;
  const pausedRef = useRef(paused);
  pausedRef.current = paused;

  useEffect(() => {
    let since = Date.now();
    let busy = false;
    const tick = async () => {
      if (busy || pausedRef.current || document.visibilityState !== 'visible') return;
      busy = true;
      const asked = Date.now();
      try {
        const recent = await fetchRecentGraph(since);
        since = asked - 2000;
        if (recent.nodes.length) reloadRef.current();
      } catch {
        /* not connected or no graph yet: try again on the next tick */
      } finally {
        busy = false;
      }
    };
    const id = window.setInterval(() => void tick(), LIVE_POLL_MS);
    return () => window.clearInterval(id);
  }, []);
}
