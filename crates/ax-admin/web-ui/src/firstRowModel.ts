// When a list page opens its first row by itself: once per arrival, and only
// when nothing is open. A list that grows while you look can also follow its
// top row. Pure; `useFirstRow` feeds it what the page shows.

export interface FirstRowInput {
  /** The page is the visible page. */
  active: boolean;
  /** The list has a fresh answer (also an empty or a failed one). */
  loaded: boolean;
  /** The row the detail shows, from the address or the page's own state. */
  openItem: string | null;
  /** The rows on screen, top first. */
  rows: readonly string[];
  /** A live list: after opening the first row, keep opening the top row as newer rows arrive. */
  follow?: boolean;
}

export interface FirstRowState {
  wasActive: boolean;
  /** The user arrived and the page has not yet decided what to open. */
  pending: boolean;
  /** The row this page opened last while it follows the top of a live list; null when it does not follow. */
  following: string | null;
  /** The page has shown `following` as its open row. Opening takes a render or two to arrive. */
  shown: boolean;
  /** What was open when the page opened `following`; the page may still report this for a look or two. */
  from: string | null;
}

export const FIRST_ROW_START: FirstRowState = { wasActive: false, pending: false, following: null, shown: false, from: null };

/**
 * One look at the page. Returns the row to open now, or null.
 *
 * An arrival is settled by the first look at a loaded list: the top row opens
 * when nothing is open; a row that is already open (named by the address, or
 * kept from an earlier visit) stays. After that nothing opens until the page
 * was left and shown again, so a closed detail stays closed and a refresh
 * moves nothing.
 *
 * A live list (`follow`) that opened its first row goes on: each loaded look
 * whose top row is another row opens that row. It stops the moment the open
 * row is not the one this page opened, which is the user choosing a row or
 * closing the detail.
 *
 * A row the page opened is not shown at once: a list refresh can render the
 * page before the address or the page's state has caught up. Until the row has
 * been shown, a look that still reports what was open before is waited out.
 */
export function firstRowStep(state: FirstRowState, input: FirstRowInput): { state: FirstRowState; open: string | null } {
  if (!input.active) return { state: FIRST_ROW_START, open: null };
  const pending = state.pending || !state.wasActive;
  if (pending) {
    if (!input.loaded) return { state: { ...FIRST_ROW_START, wasActive: true, pending: true }, open: null };
    const open = input.openItem === null ? input.rows[0] ?? null : null;
    return { state: { ...FIRST_ROW_START, wasActive: true, following: input.follow === true ? open : null }, open };
  }
  if (state.following === null) return { state, open: null };
  const showsIt = input.openItem === state.following;
  if (!showsIt) {
    // Not shown yet and still reporting the row from before: wait. Anything else is the user's choice.
    if (!state.shown && input.openItem === state.from) return { state, open: null };
    return { state: { ...state, following: null }, open: null };
  }
  const seen = state.shown ? state : { ...state, shown: true };
  const top = input.loaded ? input.rows[0] ?? null : null;
  if (top === null || top === state.following) return { state: seen, open: null };
  return { state: { ...seen, following: top, shown: false, from: state.following }, open: top };
}

/** The user chose the open row (a click on it): it stays, whatever arrives. */
export function firstRowStop(state: FirstRowState): FirstRowState {
  return state.following === null ? state : { ...state, following: null };
}

/**
 * The page itself is about to clear its open row (a new filter). A page that
 * follows then opens the top row of the new list, as on an arrival; a page
 * that does not follow is left alone.
 */
export function firstRowRefollow(state: FirstRowState): FirstRowState {
  return state.following === null ? state : { ...state, pending: true, following: null };
}
