import { useMemo, useState } from 'react';
import { CopyCode } from './Code';
import TreeListToggle, { useTreeView } from './TreeListToggle';
import { flattenJson } from '../treeViewModel';

/** How many entries of one object or array are shown at a time. */
const PAGE = 200;

function Leaf({ value }: { value: unknown }) {
  if (typeof value === 'string') return <span className="admin-json-string">{JSON.stringify(value)}</span>;
  return <span className="admin-json-literal">{String(value)}</span>;
}

function Branch({ name, entries, isArray, startOpen }: { name: string | null; entries: [string, unknown][]; isArray: boolean; startOpen: boolean }) {
  const [open, setOpen] = useState(startOpen);
  const [shown, setShown] = useState(PAGE);
  return (
    <details className="admin-json-node" open={open} onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary>
        {name !== null && <span className="admin-json-key">{name}: </span>}
        <span className="admin-json-value">{isArray ? `[${entries.length}]` : `{${entries.length}}`}</span>
      </summary>
      {/* Built only when opened: a large answer costs nothing until it is looked at. */}
      {open && (
        <div className="admin-json-children">
          {entries.slice(0, shown).map(([key, child]) => <Node key={key} name={key} value={child} startOpen={false} />)}
          {entries.length > shown && (
            <button type="button" className="btn btn-subtle" onClick={() => setShown(shown + PAGE)}>
              Show {Math.min(PAGE, entries.length - shown)} more of {entries.length - shown}
            </button>
          )}
        </div>
      )}
    </details>
  );
}

function Node({ name, value, startOpen }: { name: string | null; value: unknown; startOpen: boolean }) {
  if (typeof value === 'object' && value !== null) {
    const isArray = Array.isArray(value);
    const entries: [string, unknown][] = isArray
      ? (value as unknown[]).map((item, index): [string, unknown] => [String(index), item])
      : Object.entries(value);
    if (entries.length > 0) return <Branch name={name} entries={entries} isArray={isArray} startOpen={startOpen} />;
    value = isArray ? '[]' : '{}';
    return <div className="admin-json-row">{name !== null && <span className="admin-json-key">{name}: </span>}<span className="admin-json-value">{String(value)}</span></div>;
  }
  return <div className="admin-json-row">{name !== null && <span className="admin-json-key">{name}: </span>}<Leaf value={value} /></div>;
}

/** The data as indented JSON, for the copy button; a value JSON cannot hold is written as text. */
function asJson(value: unknown): string {
  try {
    return JSON.stringify(value, null, 2) ?? String(value);
  } catch {
    return String(value);
  }
}

/**
 * Structured tool data as a tree that opens level by level. Values are text
 * nodes. The tree is its own scroll box (focusable, so the arrow keys scroll
 * it) and has the copy button of every code block, which copies the data as JSON.
 */
export default function JsonTree({ value, label = 'Data', view = 'json' }: { value: unknown; label?: string; /** Names the place for the remembered Tree | List choice. */ view?: string }) {
  const text = useMemo(() => asJson(value), [value]);
  const [mode, setMode] = useTreeView(view);
  return (
    <div className="json-tree-wrap">
      <div className="json-tree-view"><TreeListToggle mode={mode} onMode={setMode} label={label} /></div>
      <div className="code-block json-tree-block">
        <div className="admin-json-tree" role="region" aria-label={label} tabIndex={0} data-testid="json-tree">
          {mode === 'tree' ? <Node name={null} value={value} startOpen /> : <JsonList value={value} />}
        </div>
        <CopyCode text={text} />
      </div>
    </div>
  );
}

/** The List view: one line per value with its full path, such as `files[0].path: "a.rs"`. */
function JsonList({ value }: { value: unknown }) {
  const [shown, setShown] = useState(PAGE);
  const { rows, more } = useMemo(() => flattenJson(value, shown), [value, shown]);
  return (
    <div className="admin-json-list">
      {/* fixed-list: PAGE rows at a time with "Show more" */}
      {rows.map((r) => (
        <div key={r.path} className="admin-json-row">
          <span className="admin-json-key">{r.path}: </span>
          {typeof r.value === 'object' && r.value !== null ? <span className="admin-json-value">{Array.isArray(r.value) ? '[]' : '{}'}</span> : <Leaf value={r.value} />}
        </div>
      ))}
      {more > 0 && <button type="button" className="btn btn-subtle" onClick={() => setShown(shown + PAGE)}>Show {Math.min(PAGE, more)} more of {more}</button>}
    </div>
  );
}
