import { useEffect, useMemo, useState } from 'react';
import type { Tool } from '../api';
import { useActiveConnection } from '../activeConnection';
import { useQuery } from '../store/hooks';
import {
  catalogFrom, conflictFor, conflictsOf, dateText, isNew, itemsOf, mappedLines, ownerLabel, shortCommit, takeVisit,
  type SharedConflict, type SharedItem, type SharedKind,
} from '../sharedPolicyModel';
import Badge from './Badge';
import Code from './Code';
import Blade from '../ui/Blade';
import Icon from '../ui/Icon';
import { PageCard } from '../ui/Layout';
import { VirtualItems } from '../ui/VirtualList';
import '../styles/pages/shared-policy.css';

const SHARED = { action: 'shared' };
const NAMES: Record<SharedKind, { one: string; many: string; Many: string }> = {
  rule: { one: 'rule', many: 'rules', Many: 'Rules' },
  skill: { one: 'skill', many: 'skills', Many: 'Skills' },
  agent: { one: 'agent', many: 'agents', Many: 'Agents' },
};

function language(item: { path: string }): string {
  return item.path.endsWith('.toml') ? 'toml' : 'markdown';
}

function storage(): Storage | null {
  try { return window.localStorage; } catch { return null; }
}

/**
 * Rules, skills or agents that live in the clients' folders of the repository
 * (Claude Code, GitHub Copilot, Cursor, Codex, ax): who shared each, its source,
 * what is new since the last visit, and conflicts, which ax never resolves alone.
 */
export default function SharedPolicy({ kind, tools }: { kind: SharedKind; tools: readonly Tool[] }) {
  const connection = useActiveConnection();
  const allowed = tools.some((tool) => tool.name === 'ax_policy_index');
  const query = useQuery('ax_policy_index', allowed ? SHARED : null, { maxAgeMs: 30_000 });
  const catalog = useMemo(() => (query.result?.isError ? null : catalogFrom(query.result?.structuredContent)), [query.result]);
  const items = useMemo(() => itemsOf(catalog, kind), [catalog, kind]);
  const conflicts = useMemo(() => conflictsOf(catalog, kind), [catalog, kind]);
  const [lastVisit, setLastVisit] = useState<number | null>(null);
  const [open, setOpen] = useState<SharedItem | null>(null);
  const [conflict, setConflict] = useState<SharedConflict | null>(null);
  const n = NAMES[kind];

  useEffect(() => {
    setLastVisit(takeVisit(storage(), `ax-admin.shared-policy.${connection.id}.${kind}`, Date.now()));
  }, [connection.id, kind]);

  if (!allowed || (!query.loading && catalog === null) || (catalog !== null && items.length === 0 && conflicts.length === 0)) return null;
  const fresh = items.filter((item) => isNew(item, lastVisit)).length;
  const colleagues = items.filter((item) => item.byColleague).length;

  return (
    <PageCard
      className="shared-policy"
      title="Shared through the repository"
      description={`${n.Many} in the folders of Claude Code, GitHub Copilot, Cursor, Codex and ax. Ax reads them again after every pull.`}
      actions={(
        <div className="shared-policy-stats">
          <Badge icon="files" label={`${items.length} ${items.length === 1 ? n.one : n.many}`} />
          {colleagues > 0 && <Badge icon="organization" label={`${colleagues} from colleagues`} tone="info" />}
          {fresh > 0 && <Badge icon="sparkle" label={`${fresh} new since your last visit`} tone="ok" />}
          {conflicts.length > 0 && <Badge icon="warning" label={`${conflicts.length} ${conflicts.length === 1 ? 'conflict' : 'conflicts'}`} tone="warn" />}
        </div>
      )}
      body
    >
      {conflicts.length > 0 && (
        <VirtualItems items={conflicts} what="conflicts" estimate={44}>{(shown) => (<ul className="shared-conflicts" aria-label="Conflicts">
          {shown.map((c) => (
            <li key={`${c.reason}:${c.id}`}>
              <Icon name="warning" />
              <span className="shared-conflict-text">{c.summary}</span>
              <button type="button" className="btn btn-secondary btn-sm" onClick={() => setConflict(c)}>Compare</button>
            </li>
          ))}
        </ul>)}</VirtualItems>
      )}
      {query.loading && !catalog ? <p className="hint">Reading the repository…</p> : (
        <VirtualItems items={items} what={n.many} estimate={56}>{(shown) => (
          <ul className="shared-list" aria-label={`Shared ${n.many}`}>
            {shown.map((item) => {
              const clash = conflictFor(conflicts, item);
              return (
                <li key={item.path}>
                  <button type="button" className="shared-row" onClick={() => setOpen(item)} aria-label={`${item.id}, ${ownerLabel(item)}, ${item.formatLabel}`}>
                    <span className="shared-row-main">
                      <span className="shared-row-title">
                        <strong>{item.id}</strong>
                        {isNew(item, lastVisit) && <span className="shared-new">New since your last visit</span>}
                      </span>
                      <span className="shared-row-path">{item.path}</span>
                    </span>
                    <span className="shared-row-chips">
                      <Badge icon={item.shared ? (item.byColleague ? 'person' : 'account') : 'lock'} label={ownerLabel(item)} tone={item.byColleague ? 'info' : 'muted'} />
                      <Badge icon="file-code" label={item.formatLabel} />
                      {!item.maps && <Badge icon="eye" label="Read-only" tone="muted" />}
                      {clash && <Badge icon="warning" label="Conflict" tone="warn" />}
                      {item.date && <span className="shared-row-date">{dateText(item.date)}</span>}
                    </span>
                  </button>
                </li>
              );
            })}
          </ul>
        )}</VirtualItems>
      )}
      {open && <SharedItemBlade item={open} conflict={conflictFor(conflicts, open)} onCompare={(c) => { setOpen(null); setConflict(c); }} onClose={() => setOpen(null)} />}
      {conflict && <ConflictBlade conflict={conflict} onClose={() => setConflict(null)} />}
    </PageCard>
  );
}

function SharedItemBlade({ item, conflict, onCompare, onClose }: {
  item: SharedItem;
  conflict: SharedConflict | null;
  onCompare: (c: SharedConflict) => void;
  onClose: () => void;
}) {
  const lines = mappedLines(item);
  return (
    <Blade
      title={item.id}
      subtitle={item.description || item.path}
      meta={(
        <>
          <Badge icon={item.byColleague ? 'person' : 'account'} label={ownerLabel(item)} tone={item.byColleague ? 'info' : 'muted'} />
          <Badge icon="file-code" label={item.formatLabel} />
          {!item.maps && <Badge icon="eye" label="Read-only" tone="muted" />}
        </>
      )}
      testId="shared-item-blade"
      onClose={onClose}
      footer={(close) => (
        <>
          {conflict && <button type="button" className="btn btn-secondary" onClick={() => onCompare(conflict)}><Icon name="git-compare" /> Compare with the other version</button>}
          <button type="button" className="btn" onClick={close}>Close</button>
        </>
      )}
    >
      <div className="shared-blade">
        <dl className="shared-facts">
          <dt>Source</dt><dd><code>{item.path}</code></dd>
          <dt>Format</dt><dd>{item.formatLabel}</dd>
          <dt>Shared</dt><dd>{item.shared ? 'Committed to git: everyone who pulls has it' : 'Only on this computer: not committed'}</dd>
          {item.author && <><dt>Last change</dt><dd>{item.author}{item.date ? `, ${dateText(item.date)}` : ''}{item.commit ? ` — ${shortCommit(item.commit)}` : ''}{item.subject ? ` “${item.subject}”` : ''}</dd></>}
        </dl>
        {item.readOnlyReason
          ? <p className="settings-toast settings-toast--warn" role="note"><Icon name="eye" /> Shown read-only: {item.readOnlyReason}.</p>
          : <p className="hint">Maps one to one onto an ax {item.kind}{lines.length > 0 ? ':' : '.'}</p>}
        {!item.readOnlyReason && lines.length > 0 && <Code text={lines.join('\n')} language="yaml" copy={false} />}
        <h3 className="shared-blade-head">Text</h3>
        <Code text={item.body || '(empty)'} language={language(item)} />
      </div>
    </Blade>
  );
}

function ConflictBlade({ conflict, onClose }: { conflict: SharedConflict; onClose: () => void }) {
  return (
    <Blade
      title={`Conflict: ${conflict.id}`}
      subtitle={conflict.summary}
      meta={<Badge icon="warning" label={conflict.reason === 'same-id' ? 'Same id in two files' : 'Differs from ax policy'} tone="warn" />}
      width="lg"
      testId="shared-conflict-blade"
      onClose={onClose}
      footer={(close) => <button type="button" className="btn" onClick={close}>Close</button>}
    >
      <p className="hint">Ax does not choose between these. Keep one by editing or removing the other file, and commit that, or change the {conflict.kind} in ax.</p>
      <div className="shared-compare">
        {conflict.sides.map((side) => (
          <section key={`${side.path}:${side.label}`} className="shared-compare-side" aria-label={side.label}>
            <h3>{side.label}</h3>
            <p className="shared-row-path">{side.path}{side.date ? ` · ${dateText(side.date)}` : ''}{side.commit ? ` · ${shortCommit(side.commit)}` : ''}</p>
            <Code text={side.body || '(empty)'} language={side.path.endsWith('.toml') ? 'toml' : 'markdown'} />
          </section>
        ))}
      </div>
    </Blade>
  );
}
