import { useCallback, useMemo, useSyncExternalStore } from 'react';
import { createOnce, type Once } from './viewState';

/**
 * One action at a time (SPEC-07 U3): while a call is in flight `busy` is true
 * and a second `run` is ignored, so a double-click starts one run.
 */
export function useOnce(): { run: Once['run']; busy: boolean } {
  const once = useMemo(createOnce, []);
  const busy = useSyncExternalStore(useCallback((listener) => once.subscribe(listener), [once]), once.busy);
  return { run: once.run, busy };
}
