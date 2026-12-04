// The theme helpers the restored graph canvas uses, mapped onto the admin's
// light and dark themes (`data-theme` on <html>). The contrast math is the
// Command Center's (crates/ax-web/web-ui/src/lib/themes.ts, read only).

/** Fired on window when the admin switches between light and dark. */
export const THEME_CHANGED = 'ax-admin-graph-theme-changed';

export interface GraphTheme {
  id: string;
  colorScheme: 'light' | 'dark';
  bgPanel: string;
}

function cssHex(name: string, fallback: string): string {
  if (typeof document === 'undefined') return fallback;
  const v = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  return /^#[0-9a-f]{6}$/i.test(v) ? v : fallback;
}

/** The admin theme now on screen. */
export function currentGraphTheme(): GraphTheme {
  const id = typeof document === 'undefined' ? 'dark' : document.documentElement.getAttribute('data-theme') === 'light' ? 'light' : 'dark';
  return { id, colorScheme: id, bgPanel: cssHex('--bg-panel', id === 'light' ? '#ffffff' : '#101411') };
}

/** Kept for the ported call sites; the admin has one theme per id. */
export function themeById(id: string): GraphTheme {
  const now = currentGraphTheme();
  return now.id === id ? now : { ...now, id };
}

function relativeLuminance(hex: string): number {
  const raw = hex.replace('#', '').trim();
  if (raw.length !== 6) return 0.5;
  const toLin = (n: number) => {
    const c = n / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  const r = toLin(parseInt(raw.slice(0, 2), 16));
  const g = toLin(parseInt(raw.slice(2, 4), 16));
  const b = toLin(parseInt(raw.slice(4, 6), 16));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrastRatio(l1: number, l2: number): number {
  const a = Math.max(l1, l2);
  const b = Math.min(l1, l2);
  return (a + 0.05) / (b + 0.05);
}

function parseHexRgb(hex: string): [number, number, number] {
  const raw = hex.replace('#', '').trim();
  return [parseInt(raw.slice(0, 2), 16), parseInt(raw.slice(2, 4), 16), parseInt(raw.slice(4, 6), 16)];
}

function toHex(n: number): string {
  return Math.max(0, Math.min(255, Math.round(n)))
    .toString(16)
    .padStart(2, '0');
}

function mixHex(a: string, b: string, t: number): string {
  const [ar, ag, ab] = parseHexRgb(a);
  const [br, bg, bb] = parseHexRgb(b);
  return `#${toHex(ar + (br - ar) * t)}${toHex(ag + (bg - ag) * t)}${toHex(ab + (bb - ab) * t)}`;
}

/** WCAG 2 contrast ratio of two sRGB hex colors. */
export function contrastRatioHex(fg: string, bg: string): number {
  return contrastRatio(relativeLuminance(fg), relativeLuminance(bg));
}

const WCAG_AA = 4.5;
const WCAG_AAA = 7;

/** Mix `fg` toward white or black until contrast vs `bg` meets WCAG AAA (7:1) by default. */
export function ensureTextContrast(fg: string, bg: string, min = WCAG_AAA): string {
  if (contrastRatioHex(fg, bg) >= min) return fg.toLowerCase();
  const toward = relativeLuminance(bg) < 0.5 ? '#ffffff' : '#000000';
  let t = 0;
  for (let i = 0; i < 32; i++) {
    t = Math.min(1, t + 0.06);
    const c = mixHex(fg, toward, t);
    if (contrastRatioHex(c, bg) >= min) return c;
  }
  return toward;
}

