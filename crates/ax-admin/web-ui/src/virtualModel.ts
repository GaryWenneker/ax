// Virtual lists, without React (.agents/rules/ax-admin-infinite-scroll.mdc):
// the window maths that turn a scroll position into the rows to render, and the
// range cache that holds the pages of rows the server sent. The scrollbar of a
// virtual list spans every row from the start; only the rows in view, plus a
// little overscan, are rendered, and only the pages in view are fetched.

/** Browsers stop growing an element well before 2^25 px; a list taller than this is scaled. */
export const MAX_SCROLL_PX = 15_000_000;

export interface Layout {
  /** Every row of the list, loaded or not. */
  count: number;
  /** The height of a row that was not measured yet, in px. */
  estimate: number;
  /** Measured heights by row index; only rows that differ from the estimate need to be here. */
  sizes?: ReadonlyMap<number, number> | undefined;
}

/** The top of row `index` in the full (unscaled) list, in px. */
export function offsetOf(layout: Layout, index: number): number {
  const i = Math.max(0, Math.min(index, layout.count));
  let y = i * layout.estimate;
  if (layout.sizes) for (const [at, size] of layout.sizes) if (at < i) y += size - layout.estimate;
  return y;
}

/** The height of the whole list, in px. */
export function heightOf(layout: Layout): number {
  return offsetOf(layout, layout.count);
}

/** The row at `y` px from the top of the full list (the last row past the end). */
export function indexAt(layout: Layout, y: number): number {
  if (layout.count === 0) return 0;
  if (y <= 0) return 0;
  if (!layout.sizes || layout.sizes.size === 0) return Math.min(layout.count - 1, Math.floor(y / layout.estimate));
  // Measured rows shift the rest: search the offsets.
  let lo = 0;
  let hi = layout.count - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (offsetOf(layout, mid) <= y) lo = mid; else hi = mid - 1;
  }
  return lo;
}

/** How much the scroll height is shrunk for a list taller than `MAX_SCROLL_PX`: 1 when it is not. */
export function scaleOf(fullHeight: number, max = MAX_SCROLL_PX): number {
  return fullHeight > max ? max / fullHeight : 1;
}

export interface Window {
  /** First row to render. */
  start: number;
  /** One past the last row to render. */
  end: number;
  /** Space above the rendered rows, in scroll px. */
  before: number;
  /** Space below the rendered rows, in scroll px. */
  after: number;
  /** The scroll height of the list, in px (the full height, scaled). */
  scrollHeight: number;
}

/**
 * The rows to render at `scrollTop` in a view `viewport` px high, with `overscan`
 * rows more on each side, and the spacers that keep the scrollbar the height of
 * the whole list. `rendered` is the height the rendered rows take (measured, or
 * estimated from the layout). A list taller than `max` is scaled: a scroll
 * position then stands for a proportional place in the full list.
 */
export function windowOf(layout: Layout, scrollTop: number, viewport: number, overscan = 6, max = MAX_SCROLL_PX): Window {
  const full = heightOf(layout);
  const scale = scaleOf(full, max);
  const scrollHeight = Math.round(full * scale);
  if (layout.count === 0) return { start: 0, end: 0, before: 0, after: 0, scrollHeight: 0 };
  const top = Math.max(0, Math.min(scrollTop, Math.max(0, scrollHeight - viewport)));
  // The place in the full list the top of the view stands for.
  const y = scale === 1 ? top : top / scale;
  const first = indexAt(layout, y);
  const last = indexAt(layout, y + viewport);
  const start = Math.max(0, first - overscan);
  const end = Math.min(layout.count, last + 1 + overscan);
  const rowsHeight = offsetOf(layout, end) - offsetOf(layout, start);
  // The rendered rows sit where the view is: the row at y shows at the top of the view.
  const before = scale === 1 ? offsetOf(layout, start) : Math.max(0, top - (y - offsetOf(layout, start)));
  const after = Math.max(0, scrollHeight - before - rowsHeight);
  return { start, end, before, after, scrollHeight };
}

/**
 * The layout of a list of rows alike with one row kept at its measured height
 * (`px`): the open call of the Call log. Without it a row taller than the
 * overscan, such as a call whose details hold a long prompt, would leave the
 * window while the view is still inside it, and unmount under the reader.
 */
export function keptLayout(layout: Layout, keep: number | null | undefined, px: number | null | undefined): Layout {
  if (keep === null || keep === undefined || px === null || px === undefined) return layout;
  if (keep < 0 || keep >= layout.count || Math.abs(px - layout.estimate) <= 0.5) return layout;
  const sizes = new Map(layout.sizes ?? []);
  sizes.set(keep, px);
  return { ...layout, sizes };
}

/** The scroll position that shows row `index` at the top of the view (`align` 'start'), or just in view ('nearest'). */
export function scrollFor(layout: Layout, index: number, scrollTop: number, viewport: number, align: 'start' | 'nearest' = 'nearest', max = MAX_SCROLL_PX): number {
  const full = heightOf(layout);
  const scale = scaleOf(full, max);
  const top = offsetOf(layout, index) * scale;
  const bottom = offsetOf(layout, index + 1) * scale;
  if (align === 'start') return Math.max(0, top);
  if (top < scrollTop) return Math.max(0, top);
  if (bottom > scrollTop + viewport) return Math.max(0, bottom - viewport);
  return scrollTop;
}

/** The pages of `pageSize` rows that hold rows `start` up to (not including) `end`. */
export function pagesFor(start: number, end: number, pageSize: number): number[] {
  if (end <= start || pageSize <= 0) return [];
  const out: number[] = [];
  for (let p = Math.floor(start / pageSize); p <= Math.floor((end - 1) / pageSize); p++) out.push(p);
  return out;
}

/**
 * The pages of a list the server sent, by page number, for one list (its
 * filters and sort: the `key`). Another key empties it. The least recently
 * used pages go when more than `maxPages` are held, so a long scroll through a
 * large list keeps memory flat.
 */
export class RangeCache<T> {
  private pages = new Map<number, readonly T[]>();
  private loading = new Set<number>();
  key: string;
  readonly pageSize: number;
  readonly maxPages: number;

  constructor(pageSize: number, key = '', maxPages = 60) {
    this.pageSize = pageSize;
    this.key = key;
    this.maxPages = maxPages;
  }

  /** Start over for another list. */
  reset(key: string): void {
    this.key = key;
    this.pages.clear();
    this.loading.clear();
  }

  /** The row at `index`, when its page is here. */
  row(index: number): T | undefined {
    const page = this.pages.get(Math.floor(index / this.pageSize));
    return page?.[index % this.pageSize];
  }

  hasPage(page: number): boolean {
    return this.pages.has(page);
  }

  /** Store a page the server sent; it becomes the most recently used. */
  put(page: number, rows: readonly T[]): void {
    this.loading.delete(page);
    this.pages.delete(page);
    this.pages.set(page, rows);
    while (this.pages.size > this.maxPages) {
      const oldest = this.pages.keys().next().value as number;
      this.pages.delete(oldest);
    }
  }

  /** Mark the pages of rows `start`..`end` as used, so they are the last to go. */
  touch(start: number, end: number): void {
    for (const p of pagesFor(start, end, this.pageSize)) {
      const rows = this.pages.get(p);
      if (rows) { this.pages.delete(p); this.pages.set(p, rows); }
    }
  }

  /** The pages of rows `start`..`end` that are neither here nor being read. */
  missing(start: number, end: number): number[] {
    return pagesFor(start, end, this.pageSize).filter((p) => !this.pages.has(p) && !this.loading.has(p));
  }

  markLoading(page: number): void {
    this.loading.add(page);
  }

  /** A read that failed or was dropped: the page may be asked for again. */
  unmark(page: number): void {
    this.loading.delete(page);
  }

  isLoading(page: number): boolean {
    return this.loading.has(page);
  }

  /** Every row held, with its index, in order: what a selection or a search of the loaded rows sees. */
  loaded(): { index: number; row: T }[] {
    const out: { index: number; row: T }[] = [];
    for (const p of [...this.pages.keys()].sort((a, b) => a - b)) {
      const rows = this.pages.get(p) ?? [];
      rows.forEach((row, i) => out.push({ index: p * this.pageSize + i, row }));
    }
    return out;
  }

  get size(): number {
    return this.pages.size;
  }

  /** The pages held, in order. */
  heldPages(): number[] {
    return [...this.pages.keys()].sort((a, b) => a - b);
  }

  /** Forget one page: it is read again when it comes into view. */
  drop(page: number): void {
    this.pages.delete(page);
    this.loading.delete(page);
  }
}

/**
 * What a live refresh does with the pages of a list it holds: the pages at or
 * after `from` (the ones its seed does not cover) near the rows in view are read
 * again in place, so their rows stay on screen until the new ones arrive; the
 * pages further away are dropped and read again when they come back into view.
 * History uses it for the older weeks it loaded while scrolling (F-032).
 */
export function refreshPlan(held: readonly number[], range: { start: number; end: number } | null, pageSize: number, from = 0): { reread: number[]; drop: number[] } {
  const reread: number[] = [];
  const drop: number[] = [];
  const first = range ? Math.floor(range.start / pageSize) - 1 : -1;
  const last = range ? Math.floor(Math.max(range.start, range.end - 1) / pageSize) + 1 : -1;
  for (const page of held) {
    if (page < from) continue;
    if (range && page >= first && page <= last) reread.push(page); else drop.push(page);
  }
  return { reread, drop };
}

/**
 * Whether a range moved so far that it is a jump (a drag of the scrollbar, Page
 * Down held, a fling): its reads then wait until the scroll settles, so only the
 * window where it stops is fetched.
 */
export function isJump(previous: { start: number; end: number } | null, next: { start: number; end: number }): boolean {
  if (!previous) return false;
  return next.start >= previous.end || next.end <= previous.start;
}

/** The indexes `start` up to (not including) `end`: the rows a window renders. */
export function rangeOf(start: number, end: number): number[] {
  const out: number[] = [];
  for (let i = start; i < end; i++) out.push(i);
  return out;
}
