import { useCallback } from 'react';
import { usePersistentState } from '../store/hooks';
import { treeViewMode, treeViewName, type SortOption, type TreeViewMode } from '../treeViewModel';
import Icon from '../ui/Icon';

/** Tree or list for one view, remembered per view in this browser. */
export function useTreeView(view: string): [TreeViewMode, (mode: TreeViewMode) => void] {
  const [stored, setStored] = usePersistentState<string>(treeViewName(view), 'tree');
  const set = useCallback((mode: TreeViewMode) => setStored(mode), [setStored]);
  return [treeViewMode(stored), set];
}

/**
 * The Tree | List switch every tree in AX Admin carries, and in list mode the
 * sort choice. `sorts` with one entry or none shows no sort control.
 */
export default function TreeListToggle<K extends string>({ mode, onMode, sorts, sort, onSort, label = 'View' }: {
  mode: TreeViewMode;
  onMode: (mode: TreeViewMode) => void;
  sorts?: readonly SortOption<K>[];
  sort?: K;
  onSort?: (key: K) => void;
  /** What the switch is about, for its accessible name: "Files", "Changed files". */
  label?: string;
}) {
  return (
    <span className="tree-list-toggle">
      <span className="segmented segmented--small" role="radiogroup" aria-label={`${label}: tree or list`}>
        <button type="button" role="radio" aria-checked={mode === 'tree'} className="segmented-item" onClick={() => onMode('tree')} title="Folders as a tree">
          <Icon name="list-tree" /> Tree
        </button>
        <button type="button" role="radio" aria-checked={mode === 'list'} className="segmented-item" onClick={() => onMode('list')} title="Every item on one line with its full path">
          <Icon name="list-flat" /> List
        </button>
      </span>
      {mode === 'list' && sorts && sorts.length > 1 && sort !== undefined && onSort && (
        <label className="tree-list-sort">
          <span className="sr-only">Sort {label.toLowerCase()} by</span>
          <Icon name="sort-precedence" />
          <select className="settings-input select-compact" value={sort} onChange={(e) => onSort(e.target.value as K)} aria-label={`Sort ${label.toLowerCase()} by`}>
            {/* fixed-list: the sort choices of one list */}
            {sorts.map((s) => <option key={s.key} value={s.key}>{s.label}</option>)}
          </select>
        </label>
      )}
    </span>
  );
}
