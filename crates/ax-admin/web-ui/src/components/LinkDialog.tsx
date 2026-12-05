import { useEffect, useMemo, useState } from 'react';
import { linksTo, loadSource, type Manage } from '../linkModel';
import type { PolicyItem } from '../policyModel';
import Dialog from '../ui/Dialog';
import Icon from '../ui/Icon';
import { Skeleton } from '../ui/Layout';
import Badge from './Badge';

const keyOf = (item: PolicyItem) => `${item.kind}/${item.scope}/${item.id}`;

/**
 * Picks a rule or skill to relate `item` to. The page that opened the dialog
 * does the linking and reports how it went, so a pick is never lost with the dialog.
 */
export default function LinkDialog({ item, targets, manage, onClose, onPick }: {
  item: PolicyItem;
  /** Every rule and skill, this item included. */
  targets: readonly PolicyItem[];
  manage: Manage;
  onClose: () => void;
  onPick: (to: PolicyItem) => void;
}) {
  const [body, setBody] = useState<string | null>(null);
  const [locked, setLocked] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [text, setText] = useState('');

  // The saved text says what is linked already.
  useEffect(() => {
    let live = true;
    loadSource(manage, item).then(
      (loaded) => { if (live) { setBody(loaded.body); setLocked(loaded.locked); } },
      (e: unknown) => { if (live) setError(e instanceof Error ? e.message : 'Could not load it'); },
    );
    return () => { live = false; };
  }, [item, manage]);

  const others = useMemo(() => targets.filter((t) => keyOf(t) !== keyOf(item)), [targets, item]);
  const linked = useMemo(
    () => new Set(body === null ? [] : others.filter((t) => linksTo(body, t, targets)).map(keyOf)),
    [body, others, targets],
  );
  const shown = useMemo(() => {
    const words = text.toLowerCase().split(/\s+/).filter(Boolean);
    return others
      .filter((t) => words.every((w) => `${t.kind} ${t.id} ${t.description}`.toLowerCase().includes(w)))
      .sort((a, b) => a.id.localeCompare(b.id) || a.kind.localeCompare(b.kind));
  }, [others, text]);

  const inert = body === null || locked;

  return (
    <Dialog
      title={`Link ${item.id}`}
      subtitle="Pick a related rule or skill. Both get a link to the other under Related."
      size="lg"
      onClose={onClose}
      footer={
        <div className="admin-actions admin-actions--end">
          {error && <span className="drawer-error" role="alert">{error}</span>}
          <button type="button" className="btn btn-subtle" onClick={onClose}>Cancel</button>
        </div>
      }
    >
      <div className="link-pick">
        {locked && (
          <p className="policy-readonly" role="note"><Icon name="lock" /> {item.id} lives in a configured policy root, so it cannot be changed from here. Change it where that root is kept.</p>
        )}
        <div className="search-field">
          <Icon name="search" />
          <input
            type="search"
            className="search-input"
            placeholder="Filter rules and skills by name"
            aria-label="Filter rules and skills"
            value={text}
            onChange={(e) => setText(e.target.value)}
            autoFocus
          />
        </div>
        {body === null && !error ? <Skeleton lines={6} /> : shown.length === 0 ? (
          <p className="hint link-pick-empty">No rule or skill matches.</p>
        ) : (
          <ul className="link-pick-list" aria-label="Rules and skills">
            {shown.map((to) => {
              const key = keyOf(to);
              const isLinked = linked.has(key);
              return (
                <li key={key}>
                  <button
                    type="button"
                    className="admin-row link-pick-row"
                    disabled={isLinked}
                    aria-disabled={inert ? true : undefined}
                    onClick={() => { if (!inert) onPick(to); }}
                  >
                    <Badge icon={to.kind === 'rule' ? 'law' : 'book'} label={to.kind} />
                    <span className="admin-row-main">
                      <span className="admin-row-title mono">{to.id}</span>
                      {to.description && <span className="admin-row-sub">{to.description}</span>}
                    </span>
                    {isLinked ? <Badge icon="link" label="linked" tone="ok" />
                      : to.scope !== 'project' ? <Badge icon="lock" label="one way" /> : null}
                  </button>
                </li>
              );
            })}
          </ul>
        )}
      </div>
    </Dialog>
  );
}
