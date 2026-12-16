import { useState } from 'react';
import { UI_LOCALE } from '../locale';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import { useQuery } from '../store/hooks';
import { bulkKeepCall, ignoreCall } from '../conflictMergeModel';
import type { SharedConflict, SharedKind } from '../sharedPolicyModel';
import Badge from './Badge';
import ConfirmDialog from './ConfirmDialog';
import Icon from '../ui/Icon';
import { Checkbox } from '../ui/Controls';
import { VirtualItems } from '../ui/VirtualList';

type Bulk = 'keep' | 'keep-trash' | 'ignore';

interface TrashBatch { id: string; kind: string; item: string; trashedAt: number; entries: { path: string; at: string }[] }

const keyOf = (c: SharedConflict) => `${c.reason}:${c.kind}:${c.id}`;

const BULK: Record<Bulk, { label: string; question: (n: number) => string; message: string }> = {
  keep: {
    label: 'Keep text in effect',
    question: (n) => `Give every file the text in effect, for ${n} ${n === 1 ? 'conflict' : 'conflicts'}?`,
    message: 'Each file of this project with that id gets the text agents use now; its own frontmatter stays. Nothing is deleted.',
  },
  'keep-trash': {
    label: 'Keep in effect, trash the rest',
    question: (n) => `Keep the file in effect and trash the others, for ${n} ${n === 1 ? 'conflict' : 'conflicts'}?`,
    message: 'The other files of this project go to .ax/trash/policy (a skill with its whole folder). You can put them back under Trash below.',
  },
  ignore: {
    label: 'Ignore',
    question: (n) => `Ignore ${n} ${n === 1 ? 'conflict' : 'conflicts'}?`,
    message: 'No file changes. Each one is hidden until one of its texts changes, and can be shown again under Ignored.',
  },
};

/**
 * The conflicts of one kind: select several and settle them in one go (keep the
 * text in effect, trash the other files, or ignore), open one to merge it line by
 * line, show ignored ones again, and put trashed files back.
 */
export default function ConflictTools({ kind, conflicts, ignored, onOpen, onDone }: {
  kind: SharedKind;
  conflicts: SharedConflict[];
  ignored: SharedConflict[];
  onOpen: (c: SharedConflict) => void;
  onDone: (text: string, ok: boolean) => void;
}) {
  const connection = useActiveConnection();
  const [selected, setSelected] = useState<ReadonlySet<string>>(new Set());
  const [asking, setAsking] = useState<Bulk | null>(null);
  const [busy, setBusy] = useState(false);
  const [showIgnored, setShowIgnored] = useState(false);
  const [showTrash, setShowTrash] = useState(false);
  const trash = useQuery('ax_policy_index', showTrash ? { action: 'trash' } : null, { maxAgeMs: 5_000 });
  const batches = ((trash.result?.structuredContent as { batches?: TrashBatch[] } | undefined)?.batches ?? []).filter((b) => b.kind === kind);
  const chosen = conflicts.filter((c) => selected.has(keyOf(c)));
  const all: boolean | 'mixed' = selected.size === 0 ? false : chosen.length === conflicts.length ? true : 'mixed';

  const call = async (args: Record<string, unknown>) => {
    const r = await callTool(connection.id, 'ax_policy_index', args);
    if (r.isError) throw new Error(r.text || 'Failed');
    return (r.structuredContent ?? {}) as Record<string, unknown>;
  };

  const runBulk = async (what: Bulk) => {
    setBusy(true);
    let done = 0;
    const failed: string[] = [];
    for (const c of chosen) {
      const args = what === 'ignore' ? ignoreCall(c) : bulkKeepCall(c, what === 'keep-trash');
      if (!args) { failed.push(`${c.id} (no file of this project, or too long)`); continue; }
      try { await call(args as unknown as Record<string, unknown>); done++; } catch (e) { failed.push(`${c.id}: ${e instanceof Error ? e.message : 'failed'}`); }
    }
    setBusy(false);
    setAsking(null);
    setSelected(new Set());
    const verb = what === 'ignore' ? 'ignored' : 'settled';
    onDone(failed.length === 0 ? `${done} ${done === 1 ? 'conflict' : 'conflicts'} ${verb}.` : `${done} ${verb}; not done: ${failed.join('; ')}`, failed.length === 0);
  };

  const unignore = async (c: SharedConflict) => {
    try { await call({ action: 'resolve', kind: c.kind, id: c.id, unignore: true }); onDone(`${c.id} is shown again.`, true); } catch (e) { onDone(e instanceof Error ? e.message : 'Failed', false); }
  };
  const restore = async (b: TrashBatch) => {
    try {
      const r = await call({ action: 'trash-restore', id: b.id });
      const skipped = Array.isArray(r.skipped) ? r.skipped as string[] : [];
      onDone(skipped.length === 0 ? `${b.item} put back.` : `${b.item}: ${skipped.join(', ')} exists again and was left in the trash.`, skipped.length === 0);
      void trash.refetch();
    } catch (e) { onDone(e instanceof Error ? e.message : 'Failed', false); }
  };

  return (
    <div className="conflict-tools">
      {conflicts.length > 0 && (
        <>
          <div className="conflict-bulk" role="toolbar" aria-label="Conflicts">
            <Checkbox state={all} label="Select all conflicts" onChange={() => setSelected(all === true ? new Set() : new Set(conflicts.map(keyOf)))} />
            <span className="hint">{chosen.length > 0 ? `${chosen.length} of ${conflicts.length} selected` : `${conflicts.length} ${conflicts.length === 1 ? 'conflict' : 'conflicts'}`}</span>
            {(['keep', 'keep-trash', 'ignore'] as const).map((b) => (
              <button key={b} type="button" className="btn btn-secondary btn-sm" disabled={chosen.length === 0 || busy} onClick={() => setAsking(b)} data-testid={`conflict-bulk-${b}`}>
                <Icon name={b === 'ignore' ? 'eye-closed' : b === 'keep' ? 'check-all' : 'trash'} /> {BULK[b].label}
              </button>
            ))}
          </div>
          <VirtualItems items={conflicts} what="conflicts" estimate={44}>{(shown) => (
            <ul className="shared-conflicts" aria-label="Conflicts">
              {shown.map((c) => (
                <li key={keyOf(c)} className={selected.has(keyOf(c)) ? 'is-selected' : undefined}>
                  <Checkbox state={selected.has(keyOf(c))} label={`Select ${c.id}`} onChange={() => { const n = new Set(selected); if (n.has(keyOf(c))) n.delete(keyOf(c)); else n.add(keyOf(c)); setSelected(n); }} />
                  <Icon name="warning" />
                  <span className="shared-conflict-text">{c.summary}</span>
                  <button type="button" className="btn btn-secondary btn-sm" onClick={() => onOpen(c)} data-testid="conflict-open"><Icon name="git-compare" /> Resolve</button>
                </li>
              ))}
            </ul>
          )}</VirtualItems>
        </>
      )}
      <div className="conflict-more">
        {ignored.length > 0 && <button type="button" className="btn btn-subtle btn-sm" aria-expanded={showIgnored} onClick={() => setShowIgnored(!showIgnored)}><Icon name={showIgnored ? 'chevron-down' : 'chevron-right'} /> Ignored ({ignored.length})</button>}
        <button type="button" className="btn btn-subtle btn-sm" aria-expanded={showTrash} onClick={() => setShowTrash(!showTrash)} data-testid="conflict-trash-open"><Icon name={showTrash ? 'chevron-down' : 'chevron-right'} /> Trash</button>
      </div>
      {showIgnored && ignored.length > 0 && (
        <VirtualItems items={ignored} what="ignored conflicts" estimate={44}>{(shown) => (
          <ul className="shared-conflicts shared-conflicts--ignored" aria-label="Ignored conflicts">
            {shown.map((c) => (
              <li key={keyOf(c)}>
                <Icon name="eye-closed" />
                <span className="shared-conflict-text">{c.summary}</span>
                <button type="button" className="btn btn-secondary btn-sm" onClick={() => void unignore(c)}>Show again</button>
              </li>
            ))}
          </ul>
        )}</VirtualItems>
      )}
      {showTrash && (
        batches.length === 0 ? <p className="hint">{trash.loading ? 'Reading the trash…' : 'The trash is empty.'}</p> : (
          <VirtualItems items={batches} what="trashed items" estimate={56}>{(shown) => (
          <ul className="shared-conflicts shared-conflicts--trash" aria-label="Trash">
            {shown.map((b) => (
              <li key={b.id}>
                <Icon name="trash" />
                <span className="shared-conflict-text">
                  <strong>{b.item}</strong> <Badge icon="history" label={new Date(b.trashedAt).toLocaleString(UI_LOCALE)} tone="muted" />
                  <span className="shared-row-path">{b.entries.map((e) => e.path).join(', ')}</span>
                </span>
                <button type="button" className="btn btn-secondary btn-sm" onClick={() => void restore(b)}><Icon name="discard" /> Put back</button>
              </li>
            ))}
          </ul>
          )}</VirtualItems>
        )
      )}
      {asking && (
        <ConfirmDialog
          title={BULK[asking].question(chosen.length)}
          message={`${BULK[asking].message} ${chosen.map((c) => c.id).join(', ')}.`}
          confirmLabel={BULK[asking].label}
          busy={busy}
          onCancel={() => setAsking(null)}
          onConfirm={() => void runBulk(asking)}
        />
      )}
    </div>
  );
}
