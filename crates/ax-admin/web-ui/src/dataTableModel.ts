// What a DataTable shows (SPEC-07 U7), without React: the rows that match the
// search and the column filters, sorted, one page of them, and which rows
// are selected. The server sends at most `limit` rows; this works on those.

export type TableCell = string | number | null;
export type TableRow = { readonly id: string } & Readonly<Record<string, TableCell>>;

export interface TableQuery {
  /** The column to sort by. */
  sort: string;
  descending: boolean;
  /** Text to find in the searched columns; blank finds every row. */
  search: string;
  /** Column → value a row must have there; an empty value is no filter. */
  filters: Readonly<Record<string, string>>;
  /** From 0. A page past the end shows the last page. */
  page: number;
  pageSize: number;
}

export interface TableView<T> {
  /** The rows of this page. */
  rows: T[];
  /** Every row the table was given. */
  total: number;
  /** The rows that match the search and the filters. */
  matched: number;
  page: number;
  pages: number;
  /** The place of this page's first and last row among the matched ones, from 1; 0 when none matched. */
  first: number;
  last: number;
}

const cellText = (cell: TableCell | undefined): string => (cell === null || cell === undefined ? '' : String(cell));

function compare(x: TableCell | undefined, y: TableCell | undefined): number {
  const a = x ?? null;
  const b = y ?? null;
  if (a === null || b === null) return 0;
  return typeof a === 'number' && typeof b === 'number' ? a - b : String(a).localeCompare(String(b));
}

/** The rows to show for `query`. Empty cells sort last in either direction. */
export function tableView<T extends TableRow>(rows: readonly T[], query: TableQuery, searchKeys: readonly string[]): TableView<T> {
  const needle = query.search.trim().toLowerCase();
  const filters = Object.entries(query.filters).filter(([, value]) => value !== '');
  const matching = rows.filter((row) =>
    (needle === '' || searchKeys.some((key) => cellText(row[key]).toLowerCase().includes(needle)))
    && filters.every(([column, value]) => cellText(row[column]) === value));
  const sorted = [...matching].sort((a, b) => {
    const x = a[query.sort] ?? null;
    const y = b[query.sort] ?? null;
    if (x === null || y === null) return x === y ? 0 : x === null ? 1 : -1;
    const order = compare(x, y);
    return query.descending ? -order : order;
  });
  const size = Math.max(1, Math.floor(query.pageSize));
  const pages = Math.max(1, Math.ceil(sorted.length / size));
  const page = Math.min(Math.max(0, Math.floor(query.page)), pages - 1);
  const shown = sorted.slice(page * size, page * size + size);
  return {
    rows: shown,
    total: rows.length,
    matched: sorted.length,
    page,
    pages,
    first: shown.length === 0 ? 0 : page * size + 1,
    last: shown.length === 0 ? 0 : page * size + shown.length,
  };
}

/** The values a column can be filtered on: each distinct non-empty cell, in order. */
export function filterValues(rows: readonly TableRow[], column: string): string[] {
  const values = new Set<string>();
  for (const row of rows) {
    const cell = row[column];
    if (cell !== null && cell !== undefined && cell !== '') values.add(String(cell));
  }
  return [...values].sort((a, b) => {
    const x = Number(a);
    const y = Number(b);
    return Number.isFinite(x) && Number.isFinite(y) ? x - y : a.localeCompare(b);
  });
}

export type PickedState = 'none' | 'some' | 'all';

/** Selects or unselects one row. */
export function pickOne(picked: ReadonlySet<string>, id: string): Set<string> {
  const next = new Set(picked);
  if (next.has(id)) next.delete(id); else next.add(id);
  return next;
}

/** Selects every row of `ids`, or unselects them when they are all selected. */
export function pickAll(picked: ReadonlySet<string>, ids: readonly string[]): Set<string> {
  const next = new Set(picked);
  const all = ids.length > 0 && ids.every((id) => next.has(id));
  for (const id of ids) {
    if (all) next.delete(id); else next.add(id);
  }
  return next;
}

/** How much of `ids` is selected. */
export function pickedState(picked: ReadonlySet<string>, ids: readonly string[]): PickedState {
  const count = ids.filter((id) => picked.has(id)).length;
  return count === 0 ? 'none' : count === ids.length ? 'all' : 'some';
}
