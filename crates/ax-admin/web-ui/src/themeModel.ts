// The theme of this browser: dark or light, remembered in localStorage. The
// colors themselves live in styles/design.css; the table here names them for
// the picker and for the contrast test.

import { ACCENTS, type AccentId } from './accentModel.ts';

export type ThemeId = 'dark' | 'light';

export interface AccentColors {
  /** `--accent`: fills, and text in the accent color. */
  accent: string;
  /** `--accent-dim`. */
  dim: string;
  /** `--accent-ink`: text on an accent fill. */
  ink: string;
}

export interface ThemeDef {
  id: ThemeId;
  label: string;
  icon: string;
  about: string;
  surfaces: Readonly<Record<'bg' | 'bg-side' | 'bg-panel' | 'bg-raised' | 'bg-input' | 'bg-hover', string>>;
  text: Readonly<Record<'text-hi' | 'text' | 'text-dim', string>>;
  status: Readonly<Record<'ok' | 'warn' | 'danger' | 'info', string>>;
  accents: Readonly<Record<AccentId, AccentColors>>;
}

export const THEME_KEY = 'ax-admin:theme';
export const DEFAULT_THEME: ThemeId = 'dark';

const darkAccents = Object.fromEntries(ACCENTS.map((def) => [def.id, { accent: def.accent, dim: def.dim, ink: def.ink }])) as Record<AccentId, AccentColors>;

export const THEMES: readonly [ThemeDef, ThemeDef] = [
  {
    id: 'dark',
    label: 'Dark',
    icon: 'circle-filled',
    about: 'Lime on near-black, the Ax brand.',
    surfaces: { bg: '#080a09', 'bg-side': '#0b0e0c', 'bg-panel': '#101411', 'bg-raised': '#151a16', 'bg-input': '#0d110e', 'bg-hover': '#182019' },
    text: { 'text-hi': '#f2f5ef', text: '#cdd4c9', 'text-dim': '#8f9a8b' },
    status: { ok: '#7ee2a8', warn: '#f5c35b', danger: '#ff7a7a', info: '#7cc7ff' },
    accents: darkAccents,
  },
  {
    id: 'light',
    label: 'Light',
    icon: 'circle-outline',
    about: 'Dark text on a light ground, for bright rooms.',
    surfaces: { bg: '#f4f6f2', 'bg-side': '#eceee9', 'bg-panel': '#ffffff', 'bg-raised': '#f7f9f5', 'bg-input': '#ffffff', 'bg-hover': '#e6ebe3' },
    text: { 'text-hi': '#0f1410', text: '#2b332c', 'text-dim': '#566156' },
    status: { ok: '#146c3c', warn: '#805200', danger: '#b3261e', info: '#0b5c96' },
    accents: {
      lime: { accent: '#3a6b00', dim: '#47800a', ink: '#ffffff' },
      vscode: { accent: '#0b5cad', dim: '#2a73c0', ink: '#ffffff' },
      cursor: { accent: '#1f6578', dim: '#33798c', ink: '#ffffff' },
      graphite: { accent: '#4a544d', dim: '#5d6860', ink: '#ffffff' },
      steel: { accent: '#3f546f', dim: '#52698a', ink: '#ffffff' },
      sand: { accent: '#6b5a2e', dim: '#7d6b3a', ink: '#ffffff' },
      multi: { accent: '#3a6b00', dim: '#47800a', ink: '#ffffff' },
    },
  },
];

/** A stored or typed value as a theme; anything unknown is the default. */
export function themeFrom(value: unknown): ThemeId {
  return THEMES.find((def) => def.id === value)?.id ?? DEFAULT_THEME;
}

/** Where the theme is kept and shown; the browser in the app, fakes in tests. */
export interface ThemeEnv {
  /** May throw: storage can be switched off. */
  storage: () => Pick<Storage, 'getItem' | 'setItem'>;
  root: () => { setAttribute: (name: string, value: string) => void };
}

export interface ThemeStore {
  get: () => ThemeId;
  set: (id: ThemeId) => void;
  subscribe: (listener: () => void) => () => void;
}

export function createThemeStore(env: ThemeEnv): ThemeStore {
  const listeners = new Set<() => void>();
  const show = (id: ThemeId) => {
    try {
      env.root().setAttribute('data-theme', id);
    } catch {
      // No document: nothing to color.
    }
  };
  let current = DEFAULT_THEME;
  try {
    current = themeFrom(env.storage().getItem(THEME_KEY));
  } catch {
    // Storage is unavailable: the default.
  }
  show(current);
  return {
    get: () => current,
    set: (id) => {
      const next = THEMES.find((def) => def.id === id)?.id;
      if (!next || next === current) return;
      current = next;
      show(next);
      try {
        env.storage().setItem(THEME_KEY, next);
      } catch {
        // Remembered for this page view only.
      }
      for (const listener of [...listeners]) listener();
    },
    subscribe: (listener) => {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
  };
}
