// The accent color of this browser: a fixed set of variants, remembered in
// localStorage. The colors themselves live in styles/design.css; the table
// here names them for the picker and for the contrast test.

export type AccentId = 'lime' | 'vscode' | 'cursor' | 'graphite' | 'steel' | 'sand';

export interface AccentDef {
  id: AccentId;
  label: string;
  /** `--accent`. */
  accent: string;
  /** `--accent-dim`. */
  dim: string;
  /** `--accent-ink`: text on an accent fill. */
  ink: string;
}

export const ACCENT_KEY = 'ax-admin:accent';
export const DEFAULT_ACCENT: AccentId = 'lime';

export const ACCENTS: readonly AccentDef[] = [
  { id: 'lime', label: 'Lime', accent: '#b9ff6a', dim: '#8fc94f', ink: '#0b1206' },
  { id: 'vscode', label: 'VS Code blue', accent: '#4daafc', dim: '#3b82c4', ink: '#04101c' },
  { id: 'cursor', label: 'Cursor frost', accent: '#88c0d0', dim: '#6a97a4', ink: '#06141a' },
  { id: 'graphite', label: 'Graphite', accent: '#c9d3cc', dim: '#98a39c', ink: '#0c110e' },
  { id: 'steel', label: 'Steel', accent: '#b7c6d9', dim: '#8b99ab', ink: '#0a0f16' },
  { id: 'sand', label: 'Sand', accent: '#d9cfb8', dim: '#a89f8a', ink: '#14100a' },
];

/** A stored or typed value as a variant; anything unknown is the default. */
export function accentFrom(value: unknown): AccentId {
  return ACCENTS.find((def) => def.id === value)?.id ?? DEFAULT_ACCENT;
}

/** Relative luminance of a `#rrggbb` color (WCAG 2.2). */
function luminance(hex: string): number {
  const channel = (at: number) => {
    const v = parseInt(hex.slice(at, at + 2), 16) / 255;
    return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5);
}

/** The WCAG contrast ratio of two `#rrggbb` colors, 1 to 21. */
export function contrast(a: string, b: string): number {
  const la = luminance(a);
  const lb = luminance(b);
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
}

/** Where the accent is kept and shown; the browser in the app, fakes in tests. */
export interface AccentEnv {
  /** May throw: storage can be switched off. */
  storage: () => Pick<Storage, 'getItem' | 'setItem'>;
  root: () => { setAttribute: (name: string, value: string) => void };
}

export interface AccentStore {
  get: () => AccentId;
  set: (id: AccentId) => void;
  subscribe: (listener: () => void) => () => void;
}

export function createAccentStore(env: AccentEnv): AccentStore {
  const listeners = new Set<() => void>();
  const show = (id: AccentId) => {
    try {
      env.root().setAttribute('data-accent', id);
    } catch {
      // No document: nothing to color.
    }
  };
  let current = DEFAULT_ACCENT;
  try {
    current = accentFrom(env.storage().getItem(ACCENT_KEY));
  } catch {
    // Storage is unavailable: the default.
  }
  show(current);
  return {
    get: () => current,
    set: (id) => {
      const next = ACCENTS.find((def) => def.id === id)?.id;
      if (!next || next === current) return;
      current = next;
      show(next);
      try {
        env.storage().setItem(ACCENT_KEY, next);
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
