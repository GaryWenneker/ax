// A page hears that the environment changed when ax-admin refuses its call: the call named an
// environment that is not the active one any more. That is news when another window made the
// change, and the page then says so.
//
// It is an echo when this window made the change itself: a call of the environment it left was
// still on its way or waited its turn, and is refused after the switch. Such a call says nothing
// the window does not know, so no notice follows it.

/**
 * Whether a refused call of `environment` tells this window something new.
 * `loadingOwnChange`: the window is loading a change it made itself (it switched, added, removed
 * or disconnected). `showing`: the environment it shows, or null while it shows none.
 */
export function isNews(loadingOwnChange: boolean, showing: string | null, environment: string): boolean {
  return !loadingOwnChange && showing === environment;
}
