import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { indexAt, isJump, keptLayout, offsetOf, RangeCache, refreshPlan, scrollFor, windowOf, type Layout } from '../virtualModel';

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
  /** What names the list for its scroll position: the key without a pin (another pin keeps the place). */
  resetKey?: string;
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
  /**
   * Read the held pages from page `from` on again after a live change, without
   * dropping what is on screen: the pages near the view are read in place, the
   * others are forgotten and read when they come back into view.
   */
  refresh?: (from?: number) => void;
  /** Changes whenever a page arrives: a dependency for memos over the rows. */
  version: number;
  /** Reads made and rows they brought, since the list (its key) started. */
  stats: { fetches: number; rows: number };
  /** The rows in view start at the top of the list (within the overscan). */
  atTop: () => boolean;
  /** Why the page holding row `index` could not be read (it failed or took too long), or null. */
  failedAt: (index: number) => string | null;
}

/**
 * The pin of a list whose newest rows arrive while it is open (the Call log, Runs): the list is read
 * as it stood at `pin`, so new rows never move the rows in view or the scrollbar. The pin follows
 * `newest` by itself only while the top of the list is in view (`atTop`); otherwise `fresh` says
 * newer rows wait, and `follow()` takes them in.
 */
export function useHeldPin(list: string, newest: number | null, atTop: () => boolean, tick: unknown) {
  const [held, setHeld] = useState<{ list: string; pin: number | null }>({ list, pin: newest });
  const pin = held.list === list && held.pin !== null ? held.pin : newest;
  useEffect(() => {
    if (held.list !== list || held.pin === null) { if (held.list !== list || newest !== null) setHeld({ list, pin: newest }); return; }
    if (newest !== null && newest !== held.pin && atTop()) setHeld({ list, pin: newest });
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [list, newest, tick]);
  const follow = useCallback(() => setHeld({ list, pin: newest }), [list, newest]);
  return { pin, fresh: newest !== null && pin !== null && newest !== pin, follow };
}

/** Reads of one list in flight at once; the rest wait their turn, and drop out when they leave the view. */
export const MAX_READS = 3;
/** A read that takes longer than this is shown as failed, with Try again, instead of a placeholder for ever. */
export const READ_TIMEOUT_MS = 15_000;

/** `promise`, or a failure once `ms` passed without an answer. */
function withTimeout<T>(promise: Promise<T>, ms: number): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = window.setTimeout(() => reject(new Error(`No answer within ${Math.round(ms / 1000)} s`)), ms);
    promise.then((v) => { window.clearTimeout(timer); resolve(v); }, (e: unknown) => { window.clearTimeout(timer); reject(e); });
  });
}

/** How long a jump (a drag of the scrollbar, a fling) waits for the scroll to settle before it reads. */
export const JUMP_SETTLE_MS = 120;

/**
 * The rows of a list the server sends a range at a time (offset and limit, with
 * the total), cached by page. `key` names the list (its filters and sort):
 * another key starts over at the top. `load` reads `limit` rows from `offset`.
 */
export function useRangeSource<T>({ key, resetKey, pageSize, load, seed = null, enabled = true }: {
  key: string;
  resetKey?: string;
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
  /** Pages waiting for a free read, oldest first; reads in flight; pages that failed, with why. */
  const queue = useRef<number[]>([]);
  const inFlight = useRef(0);
  const failed = useRef(new Map<number, string>());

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
    queue.current = [];
    failed.current = new Map();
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

  // Starts waiting reads while fewer than MAX_READS are in flight. A page that left the view
  // while it waited is dropped (read again when it comes back), so a fast scroll never builds a
  // line of reads for rows nobody looks at.
  const pump = useCallback(() => {
    const c = cache.current;
    const forKey = c.key;
    while (inFlight.current < MAX_READS && queue.current.length > 0) {
      const page = queue.current.shift()!;
      const range = wanted.current;
      const first = range ? Math.floor(range.start / c.pageSize) : 0;
      const last = range ? Math.floor(Math.max(range.start, range.end - 1) / c.pageSize) : 0;
      if (!range || page < first - 1 || page > last + 1) { c.unmark(page); continue; }
      inFlight.current += 1;
      setLoadingCount((n) => n + 1);
      stats.current.fetches += 1;
      let timedOut = false;
      const read = reader.current(page * c.pageSize, c.pageSize);
      const done = (result: RangePage<T>) => {
        if (live.current !== forKey) return;
        stats.current.rows += result.rows.length;
        failed.current.delete(page);
        c.put(page, result.rows);
        setTotal(result.total);
        setError(failed.current.size > 0 ? [...failed.current.values()][0]! : null);
        setVersion((v) => v + 1);
      };
      // An answer that comes after the time ran out still fills its rows.
      read.then((result) => { if (timedOut) done(result); }, () => {});
      // Tests shorten the time with `window.__axReadTimeoutMs`.
      const limit = (window as unknown as { __axReadTimeoutMs?: number }).__axReadTimeoutMs ?? READ_TIMEOUT_MS;
      withTimeout(read, limit).then(done).catch((e: unknown) => {
        if (live.current !== forKey) return;
        timedOut = true;
        c.unmark(page);
        const why = e instanceof Error ? e.message : 'The environment could not be reached';
        failed.current.set(page, why);
        // A failed read is said, never shown as the end of the list.
        setError(why);
        setVersion((v) => v + 1);
      }).finally(() => {
        inFlight.current = Math.max(0, inFlight.current - 1);
        setLoadingCount((n) => Math.max(0, n - 1));
        if (live.current === forKey) pump();
      });
    }
  }, []);

  const flush = useCallback(() => {
    timer.current = null;
    const range = wanted.current;
    if (!range || !enabled) return;
    flushed.current = range;
    const c = cache.current;
    // Nearest the view first; a page that failed waits for Try again.
    for (const page of c.missing(range.start, range.end)) {
      if (failed.current.has(page)) continue;
      c.markLoading(page);
      queue.current.push(page);
    }
    pump();
  }, [enabled, pump]);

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
    failed.current = new Map();
    setVersion((v) => v + 1);
    if (wanted.current) { flushed.current = null; flush(); }
  }, [flush]);
  const reload = useCallback(() => {
    const range = wanted.current;
    cache.current.reset(key);
    live.current = key;
    stats.current = { fetches: 0, rows: 0 };
    queue.current = [];
    failed.current = new Map();
    setError(null);
    setVersion((v) => v + 1);
    wanted.current = null;
    request(range?.start ?? 0, range?.end ?? pageSize);
  }, [key, pageSize, request]);
  const refresh = useCallback((from = 0) => {
    const c = cache.current;
    const plan = refreshPlan(c.heldPages(), wanted.current, c.pageSize, from);
    for (const page of plan.drop) c.drop(page);
    for (const page of plan.reread) {
      if (c.isLoading(page) || queue.current.includes(page)) continue;
      c.markLoading(page);
      queue.current.push(page);
    }
    if (plan.drop.length > 0) setVersion((v) => v + 1);
    pump();
  }, [pump]);

  return useMemo(() => ({
    key,
    ...(resetKey !== undefined ? { resetKey } : {}),
    total: total ?? seedTotal,
    row: (index: number) => cache.current.row(index),
    loaded: () => cache.current.loaded(),
    request,
    loading: loadingCount > 0,
    error,
    retry,
    reload,
    refresh,
    version,
    stats: stats.current,
    atTop: () => (wanted.current?.start ?? 0) === 0,
    failedAt: (index: number) => failed.current.get(Math.floor(index / cache.current.pageSize)) ?? null,
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }), [key, resetKey, total, seedTotal, request, loadingCount, error, retry, reload, refresh, version]);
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
    atTop: () => true,
    failedAt: () => null,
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
  /** The height of one row: what the spacers and placeholder rows are made of. */
  rowPx: number;
}

/** How long the scroll has to rest before measured heights may change the height of the list. */
export const MEASURE_REST_MS = 250;

/**
 * Which rows of `count` to render in the scroll container (`scrollerRef`): those in
 * view plus `overscan`, with the spacer heights that keep its scrollbar the
 * height of every row. `onRange` hears which rows are rendered.
 *
 * The height of the list never changes while it is scrolled or its scrollbar is dragged, so the
 * thumb stays under the cursor and a drag to the end reaches the end:
 * - `measure: 'rows'` (lists of rows alike): the first drawn row sets the height of every row, once
 *   per list (`resetKey`); spacers and placeholder rows are made of it (`rowPx`).
 * - `measure: true` (rows of different heights, such as the weeks of History): drawn rows are
 *   measured, and the measurements are taken in only once the scroll has rested and no button is
 *   held, keeping the first row in view where it was.
 * - `measure: false`: every row is `estimate` high.
 * Nothing here moves the scroll position while the list is scrolled.
 */
export function useVirtualWindow({ count, estimate, overscan = 6, measure = false, onRange, resetKey = '', keep = null }: {
  count: number;
  estimate: number;
  overscan?: number;
  measure?: boolean | 'rows';
  onRange?: (start: number, end: number) => void;
  /**
   * A row that may be much taller than the others (the open call of the Call log), with
   * `measure: 'rows'`: it is measured and keeps its own height in the layout, so it stays
   * rendered for as long as any of it is in view, however far it reaches past the overscan.
   */
  keep?: number | null;
  /** Another value scrolls back to the top and forgets the measured heights (another filter or sort). */
  resetKey?: string;
}): VirtualWindow {
  const [element, setElement] = useState<HTMLElement | null>(null);
  const scroller = useRef<HTMLElement | null>(null);
  scroller.current = element;
  const scrollerRef = useCallback((el: HTMLElement | null) => setElement(el), []);
  const [scroll, setScroll] = useState({ top: 0, height: 600 });
  const sizes = useRef(new Map<number, number>());
  const pending = useRef(new Map<number, number>());
  const [measured, setMeasured] = useState(0);
  const [locked, setLocked] = useState<{ key: string; px: number } | null>(null);
  const rowPx = measure === 'rows' && locked !== null && locked.key === resetKey ? locked.px : estimate;
  /** The measured height of the kept row, for the row it was measured on. */
  const [kept, setKept] = useState<{ at: number; key: string; px: number } | null>(null);
  const keptPx = measure === 'rows' && keep !== null && kept !== null && kept.at === keep && kept.key === resetKey ? kept.px : null;
  /** Bumped when the kept row changes size on its own (its details finished loading). */
  const [, setResized] = useState(0);
  const top = useRef<HTMLElement | null>(null);
  const topRef = useCallback((el: HTMLElement | null) => { top.current = el; }, []);
  const base = useRef(0);
  const last = useRef(resetKey);
  /** When the list was last scrolled, and whether a button is held on it (a scrollbar drag). */
  const motion = useRef({ at: 0, held: false });
  const [rested, setRested] = useState(0);
  const stickEnd = useRef(false);

  if (last.current !== resetKey) {
    last.current = resetKey;
    sizes.current = new Map();
    pending.current = new Map();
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
    let rest = 0;
    const read = () => {
      frame = 0;
      // Where the list starts inside the scroller: the scroller can hold more than the list.
      base.current = top.current ? top.current.getBoundingClientRect().top - el.getBoundingClientRect().top + el.scrollTop : 0;
      setScroll({ top: Math.max(0, el.scrollTop - base.current), height: el.clientHeight || 600 });
    };
    // A thumb taken to the end of its track: the browser can stop less than one px of thumb travel
    // short of the end (next to a horizontal scrollbar); the end is where it was taken.
    const toEnd = () => {
      const max = el.scrollHeight - el.clientHeight;
      const perPx = el.scrollHeight / Math.max(1, el.clientHeight);
      if (max - el.scrollTop > 0.5 && max - el.scrollTop < perPx * 1.5) el.scrollTop = max;
    };
    const settle = () => {
      if (rest) window.clearTimeout(rest);
      rest = window.setTimeout(() => {
        rest = 0;
        if (Date.now() - motion.current.at < MEASURE_REST_MS) { settle(); return; }
        toEnd();
        if (motion.current.held) { settle(); return; }
        setRested((n) => n + 1);
      }, MEASURE_REST_MS);
    };
    const onScroll = () => {
      motion.current.at = Date.now();
      if (!frame) frame = window.requestAnimationFrame(read);
      settle();
    };
    const down = (e: Event) => { if (e.target instanceof Node && el.contains(e.target)) motion.current.held = true; };
    const up = () => {
      if (!motion.current.held) return;
      motion.current.held = false;
      motion.current.at = Date.now();
      toEnd();
      settle();
    };
    read();
    el.addEventListener('scroll', onScroll, { passive: true });
    window.addEventListener('pointerdown', down, true);
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', up);
    const resize = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(() => { if (!frame) frame = window.requestAnimationFrame(read); });
    resize?.observe(el);
    return () => {
      el.removeEventListener('scroll', onScroll);
      window.removeEventListener('pointerdown', down, true);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', up);
      resize?.disconnect();
      if (frame) window.cancelAnimationFrame(frame);
      if (rest) window.clearTimeout(rest);
    };
  }, [element]);

  const layout: Layout = useMemo(() => keptLayout({ count, estimate: rowPx, sizes: measure === true ? new Map(sizes.current) : undefined }, measure === true ? null : keep, keptPx),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [count, rowPx, measure, measured, keep, keptPx]);
  const win = windowOf(layout, scroll.top, scroll.height, overscan);
  // Rows alike: the rows drawn may differ from `rowPx` (an open call, a wrapped title); the spacer
  // below takes up the difference, so the list stays `count × rowPx` high whatever is drawn.
  const [drawn, setDrawn] = useState<{ start: number; end: number; px: number } | null>(null);
  const after = measure && drawn !== null && drawn.start === win.start && drawn.end === win.end
    ? Math.max(0, offsetOf(layout, count) - win.before - drawn.px)
    : win.after;

  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el || !measure) return;
    const heights = new Map<number, number>();
    el.querySelectorAll<HTMLElement>('[data-vindex]').forEach((node) => {
      const at = Number(node.dataset.vindex);
      // Fractional heights: rounded ones would add up to a list a few px off its real height.
      if (Number.isFinite(at)) heights.set(at, (heights.get(at) ?? 0) + node.getBoundingClientRect().height);
    });
    if (measure === 'rows') {
      // The usual height of the drawn rows (not placeholders) is the height of every row, set once per list.
      if (locked === null || locked.key !== resetKey) {
        const real = new Set<number>();
        el.querySelectorAll<HTMLElement>('[data-vindex]:not([aria-busy="true"])').forEach((node) => real.add(Number(node.dataset.vindex)));
        const sorted = [...heights].filter(([at]) => real.has(at)).map(([, h]) => h).sort((a, b) => a - b);
        const usual = sorted[Math.floor(sorted.length / 2)] ?? 0;
        if (usual > 4) setLocked({ key: resetKey, px: usual });
        return;
      }
    }
    let px = 0;
    for (const [at, h] of heights) if (at >= win.start && at < win.end) px += h;
    if (drawn === null || drawn.start !== win.start || drawn.end !== win.end || Math.abs(drawn.px - px) > 0.01) setDrawn({ start: win.start, end: win.end, px });
    if (measure === 'rows') {
      // The kept row (an open call) takes its own height in the layout while it is drawn;
      // out of view it keeps the height it had.
      const h = keep !== null ? heights.get(keep) : undefined;
      if (keep !== null && h !== undefined && (kept === null || kept.at !== keep || kept.key !== resetKey || Math.abs(kept.px - h) > 0.5)) {
        setKept({ at: keep, key: resetKey, px: h });
      }
      return;
    }
    // A row that differs (an open call, a week of History) is measured now and taken in when the
    // scroll rests; it keeps that height when it leaves the view.
    let changed = false;
    for (const [at, h] of heights) {
      const known = sizes.current.get(at) ?? rowPx;
      if (Math.abs(known - h) > 0.5) { pending.current.set(at, h); changed = true; } else pending.current.delete(at);
    }
    // At rest (no scroll for a moment, no button held) the change is taken in at once.
    if (changed && !motion.current.held && Date.now() - motion.current.at >= MEASURE_REST_MS) setRested((n) => n + 1);
  });

  // The scroll rested: measured heights change the list, and the first row in view keeps its place.
  useLayoutEffect(() => {
    if (measure !== true || pending.current.size === 0) return;
    const el = scroller.current;
    if (!el || motion.current.held) return;
    const current = Math.max(0, el.scrollTop - base.current);
    // At the end of the list it stays at the end; elsewhere the first row in view keeps its place.
    stickEnd.current = el.scrollHeight - el.clientHeight - el.scrollTop < 1;
    const anchor = indexAt(layout, current);
    const before = offsetOf(layout, anchor);
    const next = new Map(sizes.current);
    for (const [at, h] of pending.current) { if (Math.abs(h - rowPx) > 0.5) next.set(at, h); else next.delete(at); }
    pending.current = new Map();
    sizes.current = next;
    const after = offsetOf({ count, estimate: rowPx, sizes: next }, anchor);
    if (!stickEnd.current && anchor > 0 && Math.abs(after - before) > 0.5) el.scrollTop += after - before;
    setMeasured((n) => n + 1);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [rested]);
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el || !stickEnd.current) return;
    stickEnd.current = false;
    el.scrollTop = el.scrollHeight;
  }, [measured]);

  // The kept row can grow after it was drawn (its details load on their own): measure it again then.
  useEffect(() => {
    const el = element;
    if (!el || keep === null || measure !== 'rows' || typeof ResizeObserver === 'undefined') return undefined;
    const body = el.querySelector('tbody') ?? el.firstElementChild;
    if (!body) return undefined;
    let frame = 0;
    const watch = new ResizeObserver(() => {
      if (!frame) frame = window.requestAnimationFrame(() => { frame = 0; setResized((n) => n + 1); });
    });
    watch.observe(body);
    return () => { watch.disconnect(); if (frame) window.cancelAnimationFrame(frame); };
  }, [element, keep, measure]);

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

  return { start: win.start, end: win.end, before: win.before, after, scrollToIndex, topRef, scrollerRef, scroller: element, rowPx };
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
  // The average height of a drawn row, learnt once per list: the list's height never changes while it scrolls.
  const [learnt, setLearnt] = useState<{ count: number; px: number } | null>(null);
  const rowPx = learnt !== null && learnt.count === list.length ? learnt.px : estimate;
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
  useLayoutEffect(() => {
    if (whole || !element || shown.length < 4 || (learnt !== null && learnt.count === list.length)) return;
    const avg = (element.offsetHeight - win.before - win.after) / shown.length;
    if (avg > 4) setLearnt({ count: list.length, px: avg });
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
