import { useEffect, useMemo, useRef } from 'react';
import { FIRST_ROW_START, firstRowRefollow, firstRowStep, firstRowStop } from './firstRowModel';
import { useNavigation } from './store/hooks';

export interface FirstRowControl {
  /** The user chose a row: a live list stops following its top row. */
  stop: () => void;
  /** The page is about to clear its open row for a new filter: a list that follows goes on with the new list. */
  refollow: () => void;
}

/**
 * Opens the first row of a list page when the user arrives and no row is open
 * (see firstRowModel). `rows` are the ids on screen, top first; `loaded` says
 * the list has a fresh answer (not a kept one that is being refreshed, whose
 * first row may no longer be the first); `openItem` is the open row. `open`
 * opens a row without a step in the browser history; a page that keeps the
 * open row in the address leaves it out and gets `nav.replaceItem`. With
 * `follow` the page is a live list and keeps opening its top row until the
 * user chooses one.
 */
export function useFirstRow(rows: readonly string[], loaded: boolean, openItem: string | null, open?: (id: string) => void, options: { follow?: boolean } = {}): FirstRowControl {
  const nav = useNavigation();
  const state = useRef(FIRST_ROW_START);
  const follow = options.follow === true;
  useEffect(() => {
    const step = firstRowStep(state.current, { active: nav.active, loaded, openItem, rows, follow });
    state.current = step.state;
    if (step.open !== null) (open ?? nav.replaceItem)(step.open);
  });
  return useMemo(() => ({
    stop: () => { state.current = firstRowStop(state.current); },
    refollow: () => { state.current = firstRowRefollow(state.current); },
  }), []);
}
