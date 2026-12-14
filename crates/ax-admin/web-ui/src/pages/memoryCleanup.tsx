import { useState } from 'react';
import ConfirmDialog from '../components/ConfirmDialog';
import { cleanupFrom, DEFAULT_IDLE, forgetMessage, IDLE_CHOICES, idleLine, weightLabel, type CleanupSuggestion, type IdleChoice } from '../cleanupModel';
import { useQuery } from '../store/hooks';
import { Segmented } from '../ui/Controls';
import Icon from '../ui/Icon';
import { VirtualItems } from '../ui/VirtualList';
import { PageCard, Skeleton } from '../ui/Layout';

/**
 * Memories that no search, recall or pre-flight has returned for a long time.
 * A suggestion only: ax removes nothing by itself. Forget asks for confirmation
 * and then removes that one memory.
 */
export function CleanupCard({ canForget, onOpen, onForget }: {
  canForget: boolean;
  onOpen: (id: string) => void;
  /** Runs after the owner confirmed. */
  onForget: (s: CleanupSuggestion) => Promise<void>;
}) {
  const [idle, setIdle] = useState<IdleChoice>(DEFAULT_IDLE);
  const query = useQuery('ax_memory_manage', { action: 'cleanup', idleDays: Number(idle), scope: 'kept', limit: 500 }, { maxAgeMs: 60_000 });
  const page = cleanupFrom(query.result?.structuredContent);
  const [asking, setAsking] = useState<CleanupSuggestion | null>(null);
  return (
    <PageCard
      body
      title="Clean up"
      description="Kept memories that no search, recall or pre-flight has used for a while. They already weigh less in results. Nothing is removed unless you forget one."
    >
      <div className="filter-row" data-testid="cleanup-idle">
        <Segmented label="Not used for" value={idle} options={IDLE_CHOICES} onChange={setIdle} render={(d) => `${d} days`} />
      </div>
      {query.loading ? <Skeleton lines={3} /> : query.result?.isError || (query.error && !query.result) ? (
        <p className="hint" role="alert">Suggestions could not be read: {query.result?.text || query.error}</p>
      ) : page.suggestions.length === 0 ? (
        <p className="hint" data-testid="cleanup-empty">Every kept memory was used in the last {idle} days.</p>
      ) : (
        <VirtualItems items={page.suggestions} what="suggestions">{(shown) => (
          <ul className="calm-list cleanup-list" aria-label="Memories to clean up" data-testid="cleanup-list">
            {shown.map((s) => (
              <li key={s.id} className="cleanup-row">
                <button type="button" className="btn btn-subtle btn-sm cleanup-title" onClick={() => onOpen(s.id)} title="Open this memory">
                  <Icon name="database" /> {s.title}
                </button>
                <span className="hint">{idleLine(s)} · counts {weightLabel(s.weight)}</span>
                {canForget && (
                  <button type="button" className="btn btn-secondary btn-sm" onClick={() => setAsking(s)} aria-label={`Forget ${s.title}`}>
                    <Icon name="trash" /> Forget
                  </button>
                )}
              </li>
            ))}
          </ul>
        )}</VirtualItems>
      )}
      {asking && (
        <ConfirmDialog
          title={`Forget “${asking.title}”?`}
          message={forgetMessage(asking)}
          confirmLabel="Forget"
          onCancel={() => setAsking(null)}
          onConfirm={() => { const s = asking; setAsking(null); void onForget(s).then(() => query.refetch()); }}
        />
      )}
    </PageCard>
  );
}
