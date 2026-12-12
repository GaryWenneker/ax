// Every tree in AX Admin can also be read as a flat list (Gary, 2026-12-12:
// "overal waar een tree view is, wil ik ook een list view kunnen zien").
// The choice is kept per view; the list helpers here are shared by all trees.
// Pure, so the tests run in node.

export type TreeViewMode = 'tree' | 'list';

/** The storage name of one view's choice; `usePersistentState` keeps it in localStorage. */
export function treeViewName(view: string): string {
  return `tree-view:${view}`;
}

/** A stored choice read back: anything that is not "list" is the tree. */
export function treeViewMode(stored: unknown): TreeViewMode {
  return stored === 'list' ? 'list' : 'tree';
}

export interface SortOption<K extends string> { key: K; label: string }

/**
 * Rows sorted by `key`: 'path' by path (natural order, case-insensitive), any
 * other key by that number, highest first, then by path. Stable for ties.
 */
export function sortRows<T extends { path: string }>(rows: readonly T[], key: string, value: (row: T, key: string) => number = () => 0): T[] {
  const byPath = new Intl.Collator('en', { numeric: true, sensitivity: 'base' });
  return [...rows].sort((a, b) => (key === 'path' ? 0 : value(b, key) - value(a, key)) || byPath.compare(a.path, b.path));
}

export interface JsonRow { path: string; value: unknown }

/**
 * A JSON value as flat rows, one per leaf: `files[0].path` and its value. An
 * empty object or array is a leaf of its own. Stops after `max` rows; `more`
 * says how many leaves were left out.
 */
export function flattenJson(value: unknown, max = Number.POSITIVE_INFINITY): { rows: JsonRow[]; more: number } {
  const rows: JsonRow[] = [];
  let more = 0;
  const key = (base: string, name: string) => (/^[A-Za-z_$][\w$]*$/.test(name) ? (base ? `${base}.${name}` : name) : `${base}[${JSON.stringify(name)}]`);
  const walk = (v: unknown, path: string) => {
    if (typeof v === 'object' && v !== null) {
      const entries: [string, unknown][] = Array.isArray(v) ? v.map((item, i) => [String(i), item]) : Object.entries(v);
      if (entries.length === 0) { put(path, Array.isArray(v) ? [] : {}); return; }
      for (const [name, child] of entries) walk(child, Array.isArray(v) ? `${path}[${name}]` : key(path, name));
      return;
    }
    put(path, v);
  };
  const put = (path: string, v: unknown) => {
    if (rows.length < max) rows.push({ path: path || '(value)', value: v });
    else more += 1;
  };
  walk(value, '');
  return { rows, more };
}
