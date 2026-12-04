// Which rows of a list are ticked for a bulk action. Pure: the pages hold the
// set and pass the rows that are on screen, in screen order.

export interface Row {
  id: string;
  /** False for a row that cannot be changed here; it never joins a selection. */
  selectable: boolean;
}

export type Selection = ReadonlySet<string>;
export type TriState = 'none' | 'some' | 'all';

/** Ticks a row, or unticks it. */
export function toggle(selection: Selection, id: string): Selection {
  const next = new Set(selection);
  if (!next.delete(id)) next.add(id);
  return next;
}

/**
 * Shift+click: adds every selectable row from the anchor to the clicked row,
 * both included, in either direction. Without an anchor on screen only the
 * clicked row is added.
 */
export function selectRange(selection: Selection, rows: readonly Row[], anchor: string | null, id: string): Selection {
  const to = rows.findIndex((row) => row.id === id);
  if (to < 0) return selection;
  const found = anchor === null ? -1 : rows.findIndex((row) => row.id === anchor);
  const from = found < 0 ? to : found;
  const next = new Set(selection);
  for (const row of rows.slice(Math.min(from, to), Math.max(from, to) + 1)) {
    if (row.selectable) next.add(row.id);
  }
  return next;
}

/** Every selectable row. */
export function selectAll(rows: readonly Row[]): Selection {
  return new Set(rows.filter((row) => row.selectable).map((row) => row.id));
}

/** How much of these rows is ticked. Rows that cannot be selected do not count. */
export function triState(selection: Selection, rows: readonly Row[]): TriState {
  const selectable = rows.filter((row) => row.selectable);
  const ticked = selectable.filter((row) => selection.has(row.id)).length;
  if (ticked === 0) return 'none';
  return ticked === selectable.length ? 'all' : 'some';
}

/**
 * The checkbox above a list or on a section: all ticked clears these rows,
 * anything else ticks them all. Rows outside `rows` keep their state.
 */
export function toggleAll(selection: Selection, rows: readonly Row[]): Selection {
  const next = new Set(selection);
  if (triState(selection, rows) === 'all') {
    for (const row of rows) next.delete(row.id);
  } else {
    for (const row of rows) if (row.selectable) next.add(row.id);
  }
  return next;
}

/**
 * Drops what is no longer on screen or can no longer be selected. Returns the
 * same set when nothing changed, so a caller can store it without a new render.
 */
export function prune(selection: Selection, rows: readonly Row[]): Selection {
  const allowed = new Set(rows.filter((row) => row.selectable).map((row) => row.id));
  const next = new Set([...selection].filter((id) => allowed.has(id)));
  return next.size === selection.size ? selection : next;
}

/**
 * Where a range starts: the row last ticked while it is on screen, else the
 * open row while that is on screen, else nothing.
 */
export function anchorOr(anchor: string | null, open: string | null, rows: readonly Row[]): string | null {
  const onScreen = (id: string | null): id is string => id !== null && rows.some((row) => row.id === id);
  return onScreen(anchor) ? anchor : onScreen(open) ? open : null;
}

/**
 * Shift+Arrow: the range from the anchor now ends at `id` where it ended at
 * `previous`. Rows the range no longer covers are unticked, as in a file
 * list; rows outside both ranges keep their state. Without an anchor on
 * screen the range starts at `id`.
 */
export function extendTo(selection: Selection, rows: readonly Row[], anchor: string | null, previous: string | null, id: string): Selection {
  const at = (wanted: string | null) => (wanted === null ? -1 : rows.findIndex((row) => row.id === wanted));
  const to = at(id);
  if (to < 0) return selection;
  const from = at(anchor) < 0 ? to : at(anchor);
  const between = (a: number, b: number) => rows.slice(Math.min(a, b), Math.max(a, b) + 1);
  const next = new Set(selection);
  const was = at(previous);
  if (was >= 0) for (const row of between(from, was)) next.delete(row.id);
  for (const row of between(from, to)) if (row.selectable) next.add(row.id);
  return next;
}
