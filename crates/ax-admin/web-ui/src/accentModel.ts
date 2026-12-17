// The accent color of this browser: a fixed set of variants, remembered in
// localStorage. The colors themselves live in styles/design.css; the table
// here names them for the picker and for the contrast test.

export type AccentId = 'lime' | 'vscode' | 'cursor' | 'graphite' | 'steel' | 'sand' | 'multi';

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
  // Multi color: every navigation group has its own color (PILLAR_ACCENTS). These three are
  // what applies where no group does, such as the connect screen.
  { id: 'multi', label: 'Multi color', accent: '#b9ff6a', dim: '#8fc94f', ink: '#0b1206' },
];

/** The colors of one accent in one theme. */
export interface AccentTriple { accent: string; dim: string; ink: string }

/**
 * Multi color: the accent of each navigation group, in the dark and the light theme. The page
 * takes the color of the group it belongs to, and the sidebar shows every group in its own.
 * The keys are the ids of NAV_GROUPS in pages.ts.
 */
export const PILLAR_ACCENTS: Readonly<Record<string, { label: string; dark: AccentTriple; light: AccentTriple }>> = {
  home: { label: 'Lime', dark: { accent: '#b9ff6a', dim: '#8fc94f', ink: '#0b1206' }, light: { accent: '#3a6b00', dim: '#47800a', ink: '#ffffff' } },
  policy: { label: 'Violet', dark: { accent: '#c4a7ff', dim: '#9a80d4', ink: '#130a24' }, light: { accent: '#5b3cc4', dim: '#6d50d0', ink: '#ffffff' } },
  agents: { label: 'Orange', dark: { accent: '#ffb86b', dim: '#cc8f4c', ink: '#1c1004' }, light: { accent: '#8f4400', dim: '#a35207', ink: '#ffffff' } },
  code: { label: 'Cyan', dark: { accent: '#6ee7f2', dim: '#4fb3bd', ink: '#04181a' }, light: { accent: '#006172', dim: '#0a7384', ink: '#ffffff' } },
  reference: { label: 'Pink', dark: { accent: '#ff9ecb', dim: '#cc7aa0', ink: '#1f0612' }, light: { accent: '#a81e63', dim: '#b93474', ink: '#ffffff' } },
  activity: { label: 'Yellow', dark: { accent: '#ffe066', dim: '#c9ae45', ink: '#1a1503' }, light: { accent: '#6e5200', dim: '#80610a', ink: '#ffffff' } },
  intelligence: { label: 'Coral', dark: { accent: '#ff9a8a', dim: '#cc7a6e', ink: '#1f0805' }, light: { accent: '#b02a1a', dim: '#bf3a28', ink: '#ffffff' } },
  learned: { label: 'Mint', dark: { accent: '#7cf2b0', dim: '#5abf88', ink: '#04170d' }, light: { accent: '#00704a', dim: '#0a7f55', ink: '#ffffff' } },
  system: { label: 'Blue', dark: { accent: '#8fb8ff', dim: '#6b8fd1', ink: '#06101f' }, light: { accent: '#1d4fb0', dim: '#2f62c2', ink: '#ffffff' } },
};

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
