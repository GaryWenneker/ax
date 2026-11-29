import { useSyncExternalStore } from 'react';
import { createThemeStore, type ThemeId } from './themeModel';

/** This browser's theme. Creating it colors the page, so main.tsx imports it before the first render. */
export const themeStore = createThemeStore({
  storage: () => window.localStorage,
  root: () => document.documentElement,
});

export function useTheme(): [ThemeId, (id: ThemeId) => void] {
  return [useSyncExternalStore(themeStore.subscribe, themeStore.get), themeStore.set];
}
