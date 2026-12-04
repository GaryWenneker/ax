import type { TriState } from '../selectionModel';
import { Checkbox } from '../ui/Controls';
import Icon from '../ui/Icon';

export interface BulkAction {
  id: string;
  label: string;
  icon: string;
  danger?: boolean;
  /** Why the action cannot run on this selection, or undefined. */
  blocked?: string | undefined;
  onRun: () => void;
}

interface Props {
  /** What the rows are called, for the labels: "rules", "memories". */
  what: string;
  count: number;
  state: TriState;
  /** Set while a bulk action runs. */
  progress: { done: number; total: number } | null;
  actions: readonly BulkAction[];
  onToggleAll: () => void;
  onClear: () => void;
}

/** The bar above a list: the "select all" box, and for a selection its count and actions. */
export default function BulkBar({ what, count, state, progress, actions, onToggleAll, onClear }: Props) {
  const busy = progress !== null;
  return (
    <div className={`bulk-bar${count > 0 ? ' bulk-bar--active' : ''}`} role="toolbar" aria-label={`Actions for selected ${what}`}>
      <Checkbox
        state={state === 'all' ? true : state === 'some' ? 'mixed' : false}
        label={state === 'all' ? `Deselect all ${what}` : `Select all ${what} shown`}
        disabled={busy}
        onChange={onToggleAll}
      />
      <span className="bulk-count num" aria-live="polite">
        {busy ? `${progress.done} of ${progress.total}` : count > 0 ? `${count} selected` : 'Select all'}
      </span>
      {busy && <span className="spinner" aria-hidden="true" />}
      {count > 0 && (
        <span className="bulk-actions">
          {actions.map((action) => (
            <button
              key={action.id}
              type="button"
              className={`btn btn-sm ${action.danger ? 'btn-subtle--remove' : 'btn-secondary'}`}
              disabled={busy || action.blocked !== undefined}
              title={action.blocked}
              onClick={action.onRun}
            >
              <Icon name={action.icon} /> {action.label}
            </button>
          ))}
          <button type="button" className="btn btn-subtle btn-sm" disabled={busy} onClick={onClear}><Icon name="close" /> Clear</button>
        </span>
      )}
    </div>
  );
}
