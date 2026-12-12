import { useContext, useEffect, useState, type ReactNode } from 'react';
import { NavigationContext } from '../store/hooks';
import { filterValues, pickAll, pickedState, pickOne, tableView, type TableQuery, type TableRow } from '../dataTableModel';
import { Checkbox } from '../ui/Controls';
import Dialog from '../ui/Dialog';
import Codicon from '../ui/Icon';
import { EmptyState, Unknown } from '../ui/Layout';
import { ScrollEnd } from '../ui/InfiniteScroll';
import BulkBar, { type BulkAction } from './BulkBar';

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
  /** How many rows are shown at first, and how many more each time the end of the table comes into view. */
  pageSize?: number;
  /** The most rows the server sends; reaching it is said, as older rows are then not loaded. */
  limit?: number;
  /** Rows the server has not sent yet: read when every loaded row is shown and the end comes into view. */
  more?: { more: boolean; loading: boolean; error: string | null; onMore: () => void };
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

/**
 * The one table of the orchestration pages (SPEC-07 U7): sort by a column
 * head, search, filter by column values, scroll on through the rows,
 * select rows for a bulk action, and open a row in a drawer.
 */
export default function DataTable<T extends TableRow>({
  label, what, rows, columns, initialSort, initialDescending = false, pageSize = 25, limit, more, rowName, actions, detail, bulk, empty, toolbar,
}: Props<T>) {
  const [query, setQuery] = useState<TableQuery>({ sort: initialSort, descending: initialDescending, search: '', filters: {}, page: 0, pageSize });
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set());
  const [open, setOpen] = useState<string | null>(null);
  // A drawer is portaled over the whole app: leaving the page (a link in the drawer) closes it,
  // so it neither covers the next page nor is still open on coming back (SPEC-09 09-D).
  const active = useContext(NavigationContext)?.active ?? true;
  useEffect(() => { if (!active) setOpen(null); }, [active]);
  const view = tableView(rows, query, columns.filter((column) => column.search).map((column) => column.key));
  // A short list needs no search or filters: they come once there is something to narrow.
  // A filter shows when its column has two values or more to choose between.
  const enough = rows.length > FEW_ROWS || Boolean(more?.more) || query.search !== '';
  const searchable = enough && columns.some((column) => column.search);
  const filterable = columns.filter((column) => column.filter && (filterValues(rows, column.key).length > 1 || (query.filters[column.key] ?? '') !== ''));
  const pageIds = view.rows.map((row) => row.id);
  // Only rows that are still loaded count as selected.
  const chosen = rows.filter((row) => picked.has(row.id));
  const opened = open === null ? undefined : rows.find((row) => row.id === open);
  // Another search or filter starts at the first rows again.
  const change = (patch: Partial<TableQuery>) => setQuery((old) => ({ ...old, page: 0, pageSize, ...patch }));
  const hidden = view.matched - view.rows.length;
  const showMore = () => {
    if (hidden > 0) setQuery((old) => ({ ...old, page: 0, pageSize: old.pageSize + pageSize }));
    else more?.onMore();
  };
  const sortBy = (key: string) => setQuery((old) => ({ ...old, page: 0, pageSize, sort: key, descending: old.sort === key ? !old.descending : false }));
  const clear = () => setPicked(new Set());
  const hasActions = Boolean(actions || detail);

  const narrowed = query.search.trim() !== '' || Object.values(query.filters).some((value) => value !== '');
  const resetFilters = () => change({ search: '', filters: {} });
  // Nothing at all: one empty state with what fills the list, no search, no head, no count.
  if (rows.length === 0 && !more?.more) {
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
      {view.rows.length === 0 ? (
        <EmptyState variant="nomatch" title={`No ${what} match`} compact
          action={<button type="button" className="btn btn-secondary btn-sm" onClick={resetFilters}>Clear search and filters</button>}>
          {view.total} {what} are loaded; the search or a filter hides all of them.
        </EmptyState>
      ) : (
        <div className="orch-scroll">
          <table className="data-table-table orch-table" aria-label={label}>
            <thead>
              <tr>
                {bulk && <th scope="col" className="data-table-pick"><span className="sr-only">Selected</span></th>}
                {columns.map((column) => (
                  <th key={column.key} scope="col" className={column.numeric ? 'cell-num' : undefined} aria-sort={query.sort === column.key ? (query.descending ? 'descending' : 'ascending') : 'none'}>
                    <button type="button" className="orch-sort" onClick={() => sortBy(column.key)}>
                      {column.label}
                      <span className="orch-sort-mark" aria-hidden="true">{query.sort === column.key ? (query.descending ? '▾' : '▴') : ''}</span>
                    </button>
                  </th>
                ))}
                {hasActions && <th scope="col" className="data-table-actions-head"><span className="sr-only">Actions</span></th>}
              </tr>
            </thead>
            <tbody>
              {view.rows.map((row) => (
                <tr key={row.id} aria-selected={bulk ? picked.has(row.id) : undefined}>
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
              ))}
            </tbody>
          </table>
        </div>
      )}
      <div className="data-table-foot">
        <span className="hint" aria-live="polite">
          {view.matched === 0 ? `0 of ${view.total} ${what}` : `${view.first}–${view.last} of ${view.matched}${view.matched !== view.total ? ` (${view.total} loaded)` : ''} ${what}`}
          {limit !== undefined && view.total >= limit ? `. The latest ${limit} are loaded; older ${what} are not shown.` : ''}
        </span>
      </div>
      <ScrollEnd what={what} more={hidden > 0 || Boolean(more?.more)} loading={hidden === 0 && Boolean(more?.loading)} error={hidden === 0 ? more?.error ?? null : null} onMore={showMore} />
      {detail && opened && (
        <Dialog title={rowName(opened)} variant="drawer" onClose={() => setOpen(null)}>
          <div className="drawer-view">{detail(opened)}</div>
        </Dialog>
      )}
    </div>
  );
}
