import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { isJump, RangeCache, scrollFor, windowOf, type Layout } from '../virtualModel';

/**
 * Virtual lists (.agents/rules/ax-admin-infinite-scroll.mdc). Gary, 2026-12-12:
 * the scrollbar spans the whole list from the start, only the rows in view are
 * rendered, and only the page in view is fetched. Every list in AX Admin goes
 * through `useRangeSource` + `useVirtualWindow` (or `useVirtualItems` for a list
 * the page already holds), never through a list that grows page after page.
 */

/** One read of a range: the rows from `offset`, and how many rows the whole list has. */
export interface RangePage<T> {
  rows: readonly T[];
  total: number;
}

/** Rows the page already has for this list (the answer of its first read), so they show at once. */
export interface RangeSeed<T> {
  key: string;
  /** The rows from offset 0. */
  rows: readonly T[];
  total: number;
}

export interface RangeSource<T> {
  key: string;
  /** Rows in the whole list; null until the server said. */
  total: number | null;
  /** The row at `index`, or undefined while its page is not here. */
  row: (index: number) => T | undefined;
  /** Every row held, in order, with its index. */
  loaded: () => { index: number; row: T }[];
  /** The rows the list shows now: their pages are read when they are not here. */
  request: (start: number, end: number) => void;
  /** A page is being read. */
  loading: boolean;
  /** Why the last read failed; `retry` asks again. */
  error: string | null;
  retry: () => void;
  /** Drop every page and read what is in view again (after a change to the rows). */
  reload: () => void;
  /** Changes whenever a page arrives: a dependency for memos over the rows. */
  version: number;
  /** Reads made and rows they brought, since the list (its key) started. */
  stats: { fetches: number; rows: number };
}

/** How long a jump (a drag of the scrollbar, a fling) waits for the scroll to settle before it reads. */
export const JUMP_SETTLE_MS = 120;

/**
 * The rows of a list the server sends a range at a time (offset and limit, with
 * the total), cached by page. `key` names the list (its filters and sort):
 * another key starts over at the top. `load` reads `limit` rows from `offset`.
 */
export function useRangeSource<T>({ key, pageSize, load, seed = null, enabled = true }: {
  key: string;
  pageSize: number;
  load: (offset: number, limit: number) => Promise<RangePage<T>>;
  seed?: RangeSeed<T> | null;
  enabled?: boolean;
}): RangeSource<T> {
  const cache = useRef(new RangeCache<T>(pageSize, '\u0000'));
  const reader = useRef(load);
  reader.current = load;
  const [version, setVersion] = useState(0);
  const [total, setTotal] = useState<number | null>(null);
  const [loadingCount, setLoadingCount] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const wanted = useRef<{ start: number; end: number } | null>(null);
  const flushed = useRef<{ start: number; end: number } | null>(null);
  const timer = useRef<number | null>(null);
  const stats = useRef({ fetches: 0, rows: 0 });
  const live = useRef(key);

  const putRows = useCallback((offset: number, rows: readonly T[], all: number) => {
    const c = cache.current;
    for (let at = 0; at < rows.length; at += c.pageSize) {
      const page = Math.floor((offset + at) / c.pageSize);
      const part = rows.slice(at, at + c.pageSize);
      // A short part is a whole page only at the end of the list.
      if (part.length === c.pageSize || page * c.pageSize + part.length >= all) c.put(page, part);
    }
  }, []);

  // Another list: the pages of the one before go, and the first rows show from the seed when it is there.
  if (cache.current.key !== key) {
    cache.current.reset(key);
    live.current = key;
    wanted.current = null;
    flushed.current = null;
    stats.current = { fetches: 0, rows: 0 };
    if (seed && seed.key === key) putRows(0, seed.rows, seed.total);
  }
  const seedTotal = seed && seed.key === key ? seed.total : null;
  // A seed read again (the first rows on a refresh) replaces the pages it covers.
  const lastSeed = useRef<RangeSeed<T> | null>(null);
  useEffect(() => {
    if (!seed || seed.key !== key || lastSeed.current === seed) return;
    lastSeed.current = seed;
    putRows(0, seed.rows, seed.total);
    setTotal(seed.total);
    setVersion((v) => v + 1);
  }, [seed, key, putRows]);

  const flush = useCallback(() => {
    timer.current = null;
    const range = wanted.current;
    if (!range || !enabled) return;
    flushed.current = range;
    const c = cache.current;
    const forKey = c.key;
    for (const page of c.missing(range.start, range.end)) {
      c.markLoading(page);
      setLoadingCount((n) => n + 1);
      stats.current.fetches += 1;
      reader.current(page * c.pageSize, c.pageSize).then((result) => {
        if (live.current !== forKey) return;
        stats.current.rows += result.rows.length;
        c.put(page, result.rows);
        setTotal(result.total);
        setError(null);
        setVersion((v) => v + 1);
      }).catch((e: unknown) => {
        if (live.current !== forKey) return;
        c.unmark(page);
        // A failed read is said, never shown as the end of the list.
        setError(e instanceof Error ? e.message : 'The environment could not be reached');
      }).finally(() => setLoadingCount((n) => Math.max(0, n - 1)));
    }
  }, [enabled]);

  const request = useCallback((start: number, end: number) => {
    const next = { start, end };
    const before = wanted.current;
    wanted.current = next;
    cache.current.touch(start, end);
    if (cache.current.missing(start, end).length === 0) return;
    if (timer.current !== null) window.clearTimeout(timer.current);
    // A small step reads at once; a jump waits until the scroll stops, so only where it lands is read.
    timer.current = window.setTimeout(flush, isJump(before ?? flushed.current, next) ? JUMP_SETTLE_MS : 0);
  }, [flush]);

  // The first range: the top of the list, as soon as there is a list to read.
  useEffect(() => {
    if (!enabled) return;
    if (wanted.current === null) request(0, pageSize);
  }, [key, enabled, pageSize, request]);
  useEffect(() => () => { if (timer.current !== null) window.clearTimeout(timer.current); }, []);

  const retry = useCallback(() => {
    setError(null);
    if (wanted.current) { flushed.current = null; flush(); }
  }, [flush]);
  const reload = useCallback(() => {
    const range = wanted.current;
    cache.current.reset(key);
    live.current = key;
    stats.current = { fetches: 0, rows: 0 };
    setError(null);
    setVersion((v) => v + 1);
    wanted.current = null;
    request(range?.start ?? 0, range?.end ?? pageSize);
  }, [key, pageSize, request]);

  return useMemo(() => ({
    key,
    total: total ?? seedTotal,
    row: (index: number) => cache.current.row(index),
    loaded: () => cache.current.loaded(),
    request,
    loading: loadingCount > 0,
    error,
    retry,
    reload,
    version,
    stats: stats.current,
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }), [key, total, seedTotal, request, loadingCount, error, retry, reload, version]);
}

/**
 * A range source over rows the page already holds (an answer, a list from a
 * settings file): the same windowing, nothing to fetch.
 */
export function useArraySource<T>(key: string, items: readonly T[] | null | undefined): RangeSource<T> {
  const list = items ?? [];
  return useMemo(() => ({
    key,
    total: list.length,
    row: (index: number) => list[index],
    loaded: () => list.map((row, index) => ({ index, row })),
    request: () => {},
    loading: false,
    error: null,
    retry: () => {},
    reload: () => {},
    version: 0,
    stats: { fetches: 0, rows: 0 },
  }), [key, list]);
}

export interface VirtualWindow {
  start: number;
  end: number;
  /** Height of the spacer above the rendered rows. */
  before: number;
  /** Height of the spacer below them. */
  after: number;
  /** Bring row `index` into view. */
  scrollToIndex: (index: number, align?: 'start' | 'nearest') => void;
  /** Ref for the element just above the first row (the top spacer): where the rows start in the scroller. */
  topRef: (el: HTMLElement | null) => void;
  /** Ref for the scroll container: the element whose scrollbar spans the list. */
  scrollerRef: (el: HTMLElement | null) => void;
  /** The scroll container, once it is on screen. */
  scroller: HTMLElement | null;
}

/**
 * Which rows of `count` to render in the scroll container (`scrollerRef`): those in
 * view plus `overscan`, with the spacer heights that keep its scrollbar the
 * height of every row. `estimate` is a row's height; with `measure`, rendered
 * rows (elements with `data-vindex`) are measured, so rows that open or wrap
 * keep their place. `onRange` hears which rows are rendered.
 */
export function useVirtualWindow({ count, estimate, overscan = 6, measure = false, onRange, resetKey = '' }: {
  count: number;
  estimate: number;
  overscan?: number;
  measure?: boolean;
  onRange?: (start: number, end: number) => void;
  /** Another value scrolls back to the top and forgets the measured heights (another filter or sort). */
  resetKey?: string;
}): VirtualWindow {
  const [element, setElement] = useState<HTMLElement | null>(null);
  const scroller = useRef<HTMLElement | null>(null);
  scroller.current = element;
  const scrollerRef = useCallback((el: HTMLElement | null) => setElement(el), []);
  const [scroll, setScroll] = useState({ top: 0, height: 600 });
  const sizes = useRef(new Map<number, number>());
  const [measured, setMeasured] = useState(0);
  const top = useRef<HTMLElement | null>(null);
  const topRef = useCallback((el: HTMLElement | null) => { top.current = el; }, []);
  const base = useRef(0);
  const last = useRef(resetKey);

  if (last.current !== resetKey) {
    last.current = resetKey;
    sizes.current = new Map();
  }
  useLayoutEffect(() => {
    const el = scroller.current;
    if (el) el.scrollTop = 0;
    setScroll((s) => ({ ...s, top: 0 }));
  }, [resetKey]);

  // The scroll position and the height of the view, read once per frame.
  useEffect(() => {
    const el = element;
    if (!el) return undefined;
    let frame = 0;
    const read = () => {
      frame = 0;
      // Where the list starts inside the scroller: the scroller can hold more than the list.
      base.current = top.current ? top.current.getBoundingClientRect().top - el.getBoundingClientRect().top + el.scrollTop : 0;
      setScroll({ top: Math.max(0, el.scrollTop - base.current), height: el.clientHeight || 600 });
    };
    const onScroll = () => { if (!frame) frame = window.requestAnimationFrame(read); };
    read();
    el.addEventListener('scroll', onScroll, { passive: true });
    const resize = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(onScroll);
    resize?.observe(el);
    return () => {
      el.removeEventListener('scroll', onScroll);
      resize?.disconnect();
      if (frame) window.cancelAnimationFrame(frame);
    };
  }, [element]);

  const layout: Layout = useMemo(() => ({ count, estimate, sizes: measure ? new Map(sizes.current) : undefined }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [count, estimate, measure, measured]);
  const win = windowOf(layout, scroll.top, scroll.height, overscan);

  // Rendered rows are measured after they are drawn; a changed height moves the rows below it.
  useLayoutEffect(() => {
    if (!measure) return;
    const el = scroller.current;
    if (!el) return;
    const heights = new Map<number, number>();
    el.querySelectorAll<HTMLElement>('[data-vindex]').forEach((node) => {
      const at = Number(node.dataset.vindex);
      if (Number.isFinite(at)) heights.set(at, (heights.get(at) ?? 0) + node.offsetHeight);
    });
    let changed = false;
    for (const [at, h] of heights) {
      const known = sizes.current.get(at) ?? estimate;
      if (Math.abs(known - h) > 0.5) {
        changed = true;
        if (Math.abs(h - estimate) > 0.5) sizes.current.set(at, h); else sizes.current.delete(at);
      }
    }
    if (changed) setMeasured((n) => n + 1);
  });

  const hear = useRef(onRange);
  hear.current = onRange;
  useEffect(() => { hear.current?.(win.start, win.end); }, [win.start, win.end, count]);

  const scrollToIndex = useCallback((index: number, align: 'start' | 'nearest' = 'nearest') => {
    const el = scroller.current;
    if (!el) return;
    const current = Math.max(0, el.scrollTop - base.current);
    // A sticky head covers the top of the view: the row has to clear it.
    const head = el.querySelector<HTMLElement>('thead');
    const covered = head ? head.offsetHeight : 0;
    const target = scrollFor(layout, index, current + (align === 'nearest' ? covered : 0), el.clientHeight - covered, align);
    const next = base.current + target - (align === 'nearest' && target < current + covered ? covered : 0);
    if (Math.abs(next - el.scrollTop) > 0.5) el.scrollTop = Math.max(0, next);
  }, [layout]);

  return { start: win.start, end: win.end, before: win.before, after: win.after, scrollToIndex, topRef, scrollerRef, scroller: element };
}

/** The element that scrolls `el`: its nearest ancestor with its own scrollbar, else the page. */
export function scrollParentOf(el: HTMLElement | null): HTMLElement | null {
  for (let at = el?.parentElement ?? null; at; at = at.parentElement) {
    const { overflowY } = getComputedStyle(at);
    if (overflowY === 'auto' || overflowY === 'scroll') return at;
  }
  return document.scrollingElement as HTMLElement | null;
}

/** The data attributes that tell tests and the docs what a virtual list holds. */
export function virtualAttrs(source: Pick<RangeSource<unknown>, 'total' | 'stats'>, win: Pick<VirtualWindow, 'start' | 'end'>) {
  return {
    'data-virtual': 'true',
    'data-total': source.total ?? 0,
    'data-window': `${win.start}-${win.end}`,
    'data-fetches': source.stats.fetches,
  } as const;
}

/** A row whose page is still being read: the height of a row, so nothing jumps when it arrives. */
export function PlaceholderBar({ width = 60 }: { width?: number }) {
  return <span className="skeleton vlist-placeholder" style={{ width: `${width}%` }} aria-hidden="true" />;
}

/** The width of a placeholder bar for row `index`: varied, so a page of them does not look like a grid. */
export const placeholderWidth = (index: number) => 42 + ((index * 37) % 46);

/** Why a range could not be read, with a retry: never shown as the end of the list. */
export function RangeError({ source, what }: { source: Pick<RangeSource<unknown>, 'error' | 'retry'>; what: string }): ReactNode {
  if (source.error === null) return null;
  return (
    <div className="scroll-end" role="alert">
      <span className="scroll-end-error">Some {what} could not be read: {source.error}</span>
      <button type="button" className="btn btn-secondary btn-sm" onClick={source.retry}>Try again</button>
    </div>
  );
}

/** A list the page holds with at most this many rows is drawn whole; a longer one is drawn a window at a time. */
export const DRAWN_WHOLE = 80;

/**
 * A list the page already holds in memory, drawn a window at a time inside whatever scrolls
 * around it (its card, or the page). `box` goes on the element around the rows: its padding
 * stands in for the rows above and below the window, so the scrollbar spans the whole list at
 * once. Row heights are learnt from the rows drawn (their average), so any markup works.
 */
export function useVirtualItems<T>(items: readonly T[] | null | undefined, estimate = 40) {
  const list = items ?? [];
  const whole = list.length <= DRAWN_WHOLE;
  const [element, setElement] = useState<HTMLElement | null>(null);
  const [rowPx, setRowPx] = useState(estimate);
  const win = useVirtualWindow({ count: whole ? 0 : list.length, estimate: rowPx, overscan: 10 });
  const { topRef, scrollerRef } = win;
  useLayoutEffect(() => {
    // A box with its own scrollbar is the scroller itself: its rows start at its top.
    const own = element !== null && /^(auto|scroll)$/.test(getComputedStyle(element).overflowY);
    topRef(own ? null : element);
    scrollerRef(whole ? null : own ? element : scrollParentOf(element));
  }, [element, whole, topRef, scrollerRef]);
  const first = whole ? 0 : win.start;
  const shown = whole ? list : list.slice(win.start, win.end);
  // The average height of the rows drawn: the window maths uses it for the rows that are not.
  useLayoutEffect(() => {
    if (whole || !element || shown.length < 4) return;
    const drawn = element.offsetHeight - win.before - win.after;
    const avg = drawn / shown.length;
    if (avg > 4 && Math.abs(avg - rowPx) > rowPx * 0.1) setRowPx(avg);
  });
  const box = {
    ref: setElement,
    'data-virtual': 'true',
    'data-total': list.length,
    ...(whole ? {} : { 'data-window': `${win.start}-${win.end}`, style: { paddingTop: win.before, paddingBottom: win.after } }),
  } as const;
  return { shown: shown as T[], first, total: list.length, box };
}

/**
 * `useVirtualItems` where a hook cannot go, such as a list inside a row of another list:
 * `children` draws the rows in the window; `first` is the index of the first of them.
 */
export function VirtualItems<T>({ items, estimate, children }: {
  items: readonly T[] | null | undefined;
  /** What the rows are called, plural, for a reader of the code: "calls". */
  what?: string;
  /** The height of a row before one is drawn. */
  estimate?: number;
  children: (shown: T[], first: number) => ReactNode;
}) {
  const v = useVirtualItems(items, estimate);
  return <div className="vitems" {...v.box}>{children(v.shown, v.first)}</div>;
}
