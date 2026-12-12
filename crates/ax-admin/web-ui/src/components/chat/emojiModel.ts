// The emoji picker without React: searching the built-in set by name and search
// words, the Recent row (kept in localStorage), and moving through the grid with
// the arrow keys. Pure, so it is tested with node.

export interface Emoji {
  /** The emoji itself. */
  e: string;
  /** Its Unicode name, lower case. */
  n: string;
  /** Extra search words, space separated. */
  k?: string;
}

export interface EmojiCategory {
  id: string;
  label: string;
  /** A codicon for the category bar. */
  icon: string;
  emoji: readonly Emoji[];
}

/** Recent reactions are kept in this localStorage key, newest first. */
export const RECENT_KEY = 'ax-admin.emoji.recent';
export const RECENT_MAX = 16;

/** What a picker shows when nothing was used yet. */
export const DEFAULT_RECENT: readonly string[] = ['👍', '❤️', '🎉', '🔥', '👀', '✅', '🚀', '😂'];

/** Minimal storage, so tests pass a Map-backed one. */
export interface KeyValueStore {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

/** The recent emoji, newest first; the default row when none (or unreadable). */
export function readRecent(store: KeyValueStore | null): string[] {
  try {
    const raw = store?.getItem(RECENT_KEY);
    const list = raw ? (JSON.parse(raw) as unknown) : null;
    if (Array.isArray(list)) {
      const clean = list.filter((x): x is string => typeof x === 'string' && x.length > 0 && x.length <= 16).slice(0, RECENT_MAX);
      if (clean.length > 0) return clean;
    }
  } catch {
    // Unreadable: start again from the default row.
  }
  return [...DEFAULT_RECENT];
}

/** `emoji` first, without a second copy, at most RECENT_MAX; written back to `store`. */
export function pushRecent(store: KeyValueStore | null, emoji: string): string[] {
  const next = [emoji, ...readRecent(store).filter((e) => e !== emoji)].slice(0, RECENT_MAX);
  try { store?.setItem(RECENT_KEY, JSON.stringify(next)); } catch { /* full or blocked: it stays for this page only */ }
  return next;
}

/**
 * Emoji whose name or search words hold every word of `query`; a word at the start
 * of the name or a search word ranks first. At most `max`.
 */
export function searchEmoji(categories: readonly EmojiCategory[], query: string, max = 120): Emoji[] {
  const words = query.toLowerCase().trim().split(/\s+/).filter(Boolean);
  if (words.length === 0) return [];
  const scored: { emoji: Emoji; score: number; order: number }[] = [];
  let order = 0;
  for (const c of categories) {
    for (const emoji of c.emoji) {
      order += 1;
      if (emoji.e === words[0]) { scored.push({ emoji, score: -1, order }); continue; }
      const hay = `${emoji.n} ${emoji.k ?? ''}`;
      if (!words.every((w) => hay.includes(w))) continue;
      const tokens = hay.split(/\s+/);
      const first = words[0] ?? '';
      const score = tokens.includes(first) ? 0 : tokens.some((t) => t.startsWith(first)) ? 1 : 2;
      scored.push({ emoji, score, order });
    }
  }
  const seen = new Set<string>();
  return scored
    .sort((a, b) => a.score - b.score || a.order - b.order)
    .map((s) => s.emoji)
    .filter((e) => (seen.has(e.e) ? false : (seen.add(e.e), true)))
    .slice(0, max);
}

/** The name of an emoji for tooltips and screen readers: "thumbs up sign". */
export function emojiName(categories: readonly EmojiCategory[], emoji: string): string {
  for (const c of categories) for (const e of c.emoji) if (e.e === emoji) return e.n;
  return emoji;
}

/** The next cell index in a grid of `count` cells, `columns` wide, for an arrow, Home or End key. */
export function moveInGrid(index: number, key: string, count: number, columns: number): number {
  if (count <= 0) return -1;
  const at = Math.max(0, Math.min(count - 1, index));
  switch (key) {
    case 'ArrowRight': return Math.min(count - 1, at + 1);
    case 'ArrowLeft': return Math.max(0, at - 1);
    case 'ArrowDown': return Math.min(count - 1, at + columns);
    case 'ArrowUp': return at - columns < 0 ? at : at - columns;
    case 'Home': return 0;
    case 'End': return count - 1;
    default: return at;
  }
}
