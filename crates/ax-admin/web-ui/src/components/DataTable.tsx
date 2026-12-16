import { useContext, useEffect, useMemo, useState, type ReactNode } from 'react';
import { NavigationContext } from '../store/hooks';
import { filterValues, pickAll, pickedState, pickOne, tableView, type TableQuery, type TableRow } from '../dataTableModel';
import { Checkbox } from '../ui/Controls';
import Dialog from '../ui/Dialog';
import Codicon from '../ui/Icon';
import { EmptyState, Unknown } from '../ui/Layout';
import { PlaceholderBar, placeholderWidth, RangeError, useArraySource, useVirtualWindow, virtualAttrs, type RangeSource } from '../ui/VirtualList';
import { rangeOf } from '../virtualModel';
import BulkBar, { type BulkAction } from './BulkBar';
import { UI_LOCALE } from '../locale.ts';

export interface DataColumn<T extends TableRow> {
  key: string;
  label: string;
  render?: (row: T) => ReactNode;
  /** Offer a filter on this column's values. */
  filter?: boolean;
  /** The search box looks in this column. */
  search?: boolean;
  /** Long text: the cell wraps instead of widening the table. */
  wrap?: boolean;
  /** Figures: right-aligned with even digits. */
  numeric?: boolean;
}

interface Props<T extends TableRow> {
  /** The table's accessible name: "Runs". */
  label: string;
  /** What a row is called, plural, for the counts and labels: "runs". */
  what: string;
  rows: readonly T[];
  columns: readonly DataColumn<T>[];
  initialSort: string;
  initialDescending?: boolean;
  /** The most rows the server sends; reaching it is said, as older rows are then not loaded. */
  limit?: number;
  /**
   * Every row on the server, read a window at a time (`useRangeSource`): the table then shows the
   * server's order and filters, and `rows` are only what the empty state looks at.
   */
  source?: RangeSource<T>;
  /** The row's name, for the labels of its buttons and the drawer. */
  rowName: (row: T) => string;
  actions?: (row: T) => ReactNode;
  /** What the drawer shows for an opened row; adds an Open button to each row. */
  detail?: (row: T) => ReactNode;
  /** Actions on the selected rows; adds a checkbox to each row. */
  bulk?: (picked: T[], clear: () => void) => BulkAction[];
  /**
   * What an empty list says: an icon, one line and the action that fills it. Without it an empty
   * list says "No <what> yet."
   */
  empty?: { icon?: string; title?: string; text?: ReactNode; action?: ReactNode };
  /** More controls at the end of the search and filter row, such as a view switch. */
  toolbar?: ReactNode;
}

/** Up to this many rows, a table shows no search or filters. */
const FEW_ROWS = 6;
/** The height of a table row before it is measured. */
const ROW_PX = 40;

/**
 * The one table of the orchestration pages (SPEC-07 U7): sort by a column
 * head, search, filter by column values, scroll through every row (a virtual
 * list: only the rows in view are drawn, and with `source` only the window in
 * view is read), select rows for a bulk action, and open a row in a drawer.
 */
export default function DataTable<T extends TableRow>({
  label, what, rows, columns, initialSort, initialDescending = false, limit, source, rowName, actions, detail, bulk, empty, toolbar,
}: Props<T>) {
  const [query, setQuery] = useState<TableQuery>({ sort: initialSort, descending: initialDescending, search: '', filters: {}, page: 0, pageSize: 1 });
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set());
  const [open, setOpen] = useState<string | null>(null);
  // A drawer is portaled over the whole app: leaving the page (a link in the drawer) closes it,
  // so it neither covers the next page nor is still open on coming back (SPEC-09 09-D).
  const active = useContext(NavigationContext)?.active ?? true;
  useEffect(() => { if (!active) setOpen(null); }, [active]);
  const remote = source !== undefined;
  // Every matching row, sorted: the virtual list draws the ones in view.
  const view = useMemo(() => tableView(rows, { ...query, page: 0, pageSize: Math.max(1, rows.length) }, columns.filter((column) => column.search).map((column) => column.key)), [rows, query, columns]);
  const viewKey = `${query.sort}|${query.descending}|${query.search}|${JSON.stringify(query.filters)}`;
  const local = useArraySource(viewKey, view.rows);
  const src: RangeSource<T> = source ?? local;
  const count = src.total ?? 0;
  const win = useVirtualWindow({ count, estimate: ROW_PX, measure: 'rows', onRange: src.request, resetKey: remote ? src.resetKey ?? src.key : viewKey });
  // A short list needs no search or filters: they come once there is something to narrow.
  // A filter shows when its column has two values or more to choose between. A server list is
  // narrowed by the server's own filters.
  const enough = !remote && (rows.length > FEW_ROWS || query.search !== '');
  const searchable = enough && columns.some((column) => column.search);
  const filterable = remote ? [] : columns.filter((column) => column.filter && (filterValues(rows, column.key).length > 1 || (query.filters[column.key] ?? '') !== ''));
  // The rows a selection can hold: every matching row, or every row read so far from the server.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const held = useMemo(() => (remote ? src.loaded().map((r) => r.row) : view.rows), [remote, src.version, src.key, view.rows]);
  const pageIds = held.map((row) => row.id);
  // Only rows that are still loaded count as selected.
  const chosen = held.filter((row) => picked.has(row.id));
  const opened = open === null ? undefined : held.find((row) => row.id === open) ?? rows.find((row) => row.id === open);
  // Another search or filter starts at the first row again.
  const change = (patch: Partial<TableQuery>) => setQuery((old) => ({ ...old, ...patch }));
  const sortBy = (key: string) => setQuery((old) => ({ ...old, sort: key, descending: old.sort === key ? !old.descending : false }));
  const clear = () => setPicked(new Set());
  const hasActions = Boolean(actions || detail);
  const columnCount = columns.length + (bulk ? 1 : 0) + (hasActions ? 1 : 0);

  const narrowed = query.search.trim() !== '' || Object.values(query.filters).some((value) => value !== '');
  const resetFilters = () => change({ search: '', filters: {} });
  // Nothing at all: one empty state with what fills the list, no search, no head, no count.
  if (count === 0 && (remote ? src.total !== null : rows.length === 0) && query.search === '' && Object.values(query.filters).every((v) => v === '')) {
    return (
      <div className="data-table data-table--empty">
        <EmptyState icon={empty?.icon ?? 'inbox'} title={empty?.title ?? `No ${what} yet`} action={empty?.action}>{empty?.text}</EmptyState>
      </div>
    );
  }

  return (
    <div className="data-table">
      {(searchable || filterable.length > 0 || toolbar) && (
        <div className="data-table-tools">
          {searchable && (
            <span className="data-table-search">
              <Codicon name="search" className="data-table-search-icon" />
              <input type="search" className="settings-input" placeholder={`Search ${what}`} aria-label={`Search ${what}`}
                value={query.search} onChange={(event) => change({ search: event.target.value })} />
            </span>
          )}
          {filterable.map((column) => (
            <select key={column.key} className="settings-input data-table-filter" aria-label={`Filter ${what} by ${column.label.toLowerCase()}`}
              value={query.filters[column.key] ?? ''} onChange={(event) => change({ filters: { ...query.filters, [column.key]: event.target.value } })}>
              <option value="">{column.label}: all</option>
              {filterValues(rows, column.key).map((value) => <option key={value} value={value}>{value.replace(/_/g, ' ')}</option>)}
            </select>
          ))}
          {narrowed && <button type="button" className="btn btn-subtle" onClick={resetFilters}>Clear</button>}
          {toolbar && <span className="data-table-toolbar">{toolbar}</span>}
        </div>
      )}
      {bulk && (
        <BulkBar what={what} count={chosen.length} state={pickedState(picked, pageIds)} progress={null}
          actions={bulk(chosen, clear)} onToggleAll={() => setPicked(pickAll(picked, pageIds))} onClear={clear} />
      )}
      {count === 0 && !remote ? (
        <EmptyState variant="nomatch" title={`No ${what} match`} compact
          action={<button type="button" className="btn btn-secondary btn-sm" onClick={resetFilters}>Clear search and filters</button>}>
          {view.total} {what} are loaded; the search or a filter hides all of them.
        </EmptyState>
      ) : (
        <div ref={win.scrollerRef} className="orch-scroll vlist" {...virtualAttrs(src, win)}>
          <table className="data-table-table orch-table" aria-label={label} aria-rowcount={count + 1}>
            <thead>
              <tr>
                {bulk && <th scope="col" className="data-table-pick"><span className="sr-only">Selected</span></th>}
                {columns.map((column) => (
                  <th key={column.key} scope="col" className={column.numeric ? 'cell-num' : undefined} aria-sort={remote ? undefined : query.sort === column.key ? (query.descending ? 'descending' : 'ascending') : 'none'}>
                    {remote ? column.label : (
                      <button type="button" className="orch-sort" onClick={() => sortBy(column.key)}>
                        {column.label}
                        <span className="orch-sort-mark" aria-hidden="true">{query.sort === column.key ? (query.descending ? '▾' : '▴') : ''}</span>
                      </button>
                    )}
                  </th>
                ))}
                {hasActions && <th scope="col" className="data-table-actions-head"><span className="sr-only">Actions</span></th>}
              </tr>
            </thead>
            <tbody>
              <tr ref={win.topRef} className="vlist-spacer" aria-hidden="true" style={{ height: win.before }} />
              {/* virtual-list: only the rows in view of every row that matches */}
              {rangeOf(win.start, win.end).map((index) => {
                const row = src.row(index);
                if (!row) {
                  return (
                    <tr key={`p${index}`} data-vindex={index} aria-rowindex={index + 2} aria-busy="true" className="data-table-placeholder" style={{ height: win.rowPx }}>
                      <td colSpan={columnCount}><PlaceholderBar width={placeholderWidth(index)} /></td>
                    </tr>
                  );
                }
                return (
                  <tr key={row.id} data-vindex={index} aria-rowindex={index + 2} aria-selected={bulk ? picked.has(row.id) : undefined}>
                    {bulk && <td className="data-table-pick"><Checkbox state={picked.has(row.id)} label={`Select ${rowName(row)}`} onChange={() => setPicked(pickOne(picked, row.id))} /></td>}
                    {columns.map((column) => {
                      const raw = row[column.key];
                      return <td key={column.key} className={column.wrap ? 'cell-wrap' : column.numeric ? 'cell-num' : undefined}>{column.render ? column.render(row) : (raw === null || raw === undefined || raw === '' || raw === '-' ? <Unknown why="Not set" /> : raw)}</td>;
                    })}
                    {hasActions && (
                      <td className="orch-actions">
                        <span className="orch-actions-inner">
                          {detail && <button type="button" className="btn btn-subtle btn-sm" aria-label={`Open ${rowName(row)}`} onClick={() => setOpen(row.id)}>Open</button>}
                          {actions?.(row)}
                        </span>
                      </td>
                    )}
                  </tr>
                );
              })}
              <tr className="vlist-spacer" aria-hidden="true" style={{ height: win.after }} />
            </tbody>
          </table>
        </div>
      )}
      <RangeError source={src} what={what} />
      <div className="data-table-foot">
        <span className="hint" aria-live="polite">
          {count === 0 ? `0 of ${view.total} ${what}` : `${count.toLocaleString(UI_LOCALE)}${!remote && count !== view.total ? ` of ${view.total}` : ''} ${what}`}
          {limit !== undefined && !remote && view.total >= limit ? `. The latest ${limit} are loaded; older ${what} are not shown.` : ''}
        </span>
      </div>
      {detail && opened && (
        <Dialog title={rowName(opened)} variant="drawer" onClose={() => setOpen(null)}>
          <div className="drawer-view">{detail(opened)}</div>
        </Dialog>
      )}
    </div>
  );
}
