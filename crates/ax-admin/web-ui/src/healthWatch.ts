// The light health watch of the active environment: when to look again, and
// what an answer means for the page. Without React, so it is tested alone.

/** Every 10 s while all is well. */
export const WATCH_BASE_MS = 10_000;
/** Never slower than once a minute. */
export const WATCH_MAX_MS = 60_000;

/** What the last look found. */
export type Look = 'up' | 'down' | 'failed';

/**
 * The wait before the next look: the base while ax answers; doubling up to the
 * maximum while it is down or AX Admin itself did not answer.
 */
export function nextDelay(previous: number, look: Look): number {
  if (look === 'up') return WATCH_BASE_MS;
  return Math.min(Math.max(previous, WATCH_BASE_MS) * 2, WATCH_MAX_MS);
}

/**
 * Any HTTP answer means the server is there (a path prefix may answer `/health`
 * with 404); only no answer at all counts as down.
 */
export function lookOf(status: number | null): Look {
  return status === null ? 'down' : 'up';
}

/** What the page does: show the banner, load again, or nothing. */
export function reaction(page: 'ready' | 'error', look: Look): 'down' | 'back' | null {
  if (look === 'failed') return null;
  if (page === 'ready' && look === 'down') return 'down';
  if (page === 'error' && look === 'up') return 'back';
  return null;
}
