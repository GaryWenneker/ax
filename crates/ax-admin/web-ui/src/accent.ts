import { useSyncExternalStore } from 'react';
import { createAccentStore, type AccentId } from './accentModel';

/** This browser's accent. Creating it colors the page, so main.tsx imports it before the first render. */
export const accentStore = createAccentStore({
  storage: () => window.localStorage,
  root: () => document.documentElement,
});

export function useAccent(): [AccentId, (id: AccentId) => void] {
  return [useSyncExternalStore(accentStore.subscribe, accentStore.get), accentStore.set];
}
