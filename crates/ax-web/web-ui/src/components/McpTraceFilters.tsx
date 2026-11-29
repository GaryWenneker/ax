import { TRACE_KIND_ORDER } from '../lib/mcpTraceEvents';
import { traceKindBadge, traceKindLabel, type TraceKind } from '../lib/mcpTrace';
import { loggingToolLabel } from '../lib/loggingPresentation';
import SettingsSelect from './ui/SettingsSelect';

/** The Logging filter sheet: kind chips, Has text, date, tool and search. */
export default function McpTraceFilters({
  kindCounts,
  kindFilter,
  onToggleKind,
  textPayloadCount,
  hasTextFilter,
  onToggleHasText,
  dateFilter,
  onDateFilter,
  dateOptions,
  toolFilter,
  onToolFilter,
  toolOptions,
  query,
  onQuery,
  filtersActive,
  onClearFilters,
}: {
  kindCounts: Record<TraceKind, number>;
  kindFilter: Set<TraceKind>;
  onToggleKind: (kind: TraceKind) => void;
  textPayloadCount: number;
  hasTextFilter: boolean;
  onToggleHasText: () => void;
  dateFilter: string;
  onDateFilter: (day: string) => void;
  dateOptions: string[];
  toolFilter: string;
  onToolFilter: (tool: string) => void;
  toolOptions: string[];
  query: string;
  onQuery: (query: string) => void;
  filtersActive: boolean;
  onClearFilters: () => void;
}) {
  return (
    <div className="mcp-trace-filters" role="search" aria-label="Filter MCP log">
      <div className="mcp-trace-filter-kinds" role="group" aria-label="Filter by kind">
        {TRACE_KIND_ORDER.map((kind) => {
          const count = kindCounts[kind];
          const active = kindFilter.has(kind);
          if (count === 0 && !active) return null;
          return (
            <button
              key={kind}
              type="button"
              className={`mcp-trace-filter-chip mcp-trace-filter-chip--${kind}${
                active ? ' mcp-trace-filter-chip--on' : ''
              }`}
              aria-pressed={active}
              title={`${active ? 'Hide' : 'Show only'} ${traceKindLabel(kind)} (toggle)`}
              onClick={() => onToggleKind(kind)}
            >
              <span className={`mcp-trace-badge mcp-trace-badge--${kind}`}>
                {traceKindBadge(kind)}
              </span>
              <span className="mcp-trace-filter-chip-label">{traceKindLabel(kind)}</span>
              <span className="mcp-trace-filter-chip-count">{count}</span>
            </button>
          );
        })}
        {(textPayloadCount > 0 || hasTextFilter) && (
          <button
            type="button"
            className={`mcp-trace-filter-chip mcp-trace-filter-chip--query${
              hasTextFilter ? ' mcp-trace-filter-chip--on' : ''
            }`}
            aria-pressed={hasTextFilter}
            title={
              hasTextFilter
                ? 'Show all events (clear text-payload filter)'
                : 'Show only events with prompt / query / text / message options'
            }
            onClick={onToggleHasText}
          >
            <span className="mcp-trace-badge mcp-trace-badge--query">TXT</span>
            <span className="mcp-trace-filter-chip-label">Has text</span>
            <span className="mcp-trace-filter-chip-count">{textPayloadCount}</span>
          </button>
        )}
      </div>
      <div className="mcp-trace-filter-controls">
        <label className="mcp-trace-filter-field">
          <span className="mcp-trace-filter-field-label">Date</span>
          <SettingsSelect
            className="mcp-trace-filter-select"
            value={dateFilter}
            onChange={(e) => onDateFilter(e.target.value)}
            aria-label="Filter by date"
          >
            <option value="">All dates</option>
            {dateOptions.map((d) => (
              <option key={d} value={d}>
                {d}
              </option>
            ))}
          </SettingsSelect>
        </label>
        <label className="mcp-trace-filter-field">
          <span className="mcp-trace-filter-field-label">Tool</span>
          <SettingsSelect
            className="mcp-trace-filter-select"
            value={toolFilter}
            onChange={(e) => onToolFilter(e.target.value)}
            aria-label="Filter by tool"
          >
            <option value="">All tools</option>
            {toolOptions.map((t) => (
              <option key={t} value={t}>
                {loggingToolLabel(t)}
              </option>
            ))}
          </SettingsSelect>
        </label>
        <label className="mcp-trace-filter-field mcp-trace-filter-field--grow">
          <span className="mcp-trace-filter-field-label">Search</span>
          <input
            type="search"
            className="mcp-trace-filter-input"
            value={query}
            placeholder="tool, args, message…"
            onChange={(e) => onQuery(e.target.value)}
            aria-label="Search log lines"
          />
        </label>
        {filtersActive && (
          <button
            type="button"
            className="btn btn-compact mcp-trace-filter-clear"
            onClick={onClearFilters}
            title="Clear all filters"
          >
            Clear filters
          </button>
        )}
      </div>
    </div>
  );
}
