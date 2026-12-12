import { useCallback, useEffect, useMemo, useState } from 'react';
import { callTool, sharedServerItems, type Tool } from '../api';
import { useActiveConnection } from '../activeConnection';
import { useQuery } from '../store/hooks';
import {
  adoptArgs, byRoute, canAdopt, catalogFrom, conflictFor, conflictsOf, dateText, isNew, itemsOf, mappedLines, ownerLabel, ROUTE_ICON, routeCounts, routeLabel,
  shortCommit, syncedText, takeVisit,
  type SharedConflict, type SharedItem, type SharedKind, type SharedRoute,
} from '../sharedPolicyModel';
import ConfirmDialog from './ConfirmDialog';
import SharedSourcesBlade from './SharedSourcesBlade';
import Badge from './Badge';
import Code from './Code';
import Blade from '../ui/Blade';
import Icon from '../ui/Icon';
import { PageCard } from '../ui/Layout';
import { VirtualItems } from '../ui/VirtualList';
import '../styles/pages/shared-policy.css';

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

const ROUTES: { id: SharedRoute | 'all'; label: string }[] = [
  { id: 'all', label: 'All' },
  { id: 'repo', label: 'Repository' },
  { id: 'global', label: 'Global' },
  { id: 'server', label: 'Servers' },
];

const describe = (e: unknown) => (e instanceof Error ? e.message : 'Something went wrong');

/**
 * Rules, skills or agents colleagues share, by all three routes: the clients'
 * folders of the repository (Claude Code, GitHub Copilot, Cursor, Codex, ax),
 * shared global locations (a synced folder or a team policy repo in ~/.ax), and
 * shared ax servers AX Admin pulls from. Who shared each, its source, what is
 * new since the last visit, and conflicts, which ax never resolves alone.
 */
export default function SharedPolicy({ kind, tools }: { kind: SharedKind; tools: readonly Tool[] }) {
  const connection = useActiveConnection();
  const allowed = tools.some((tool) => tool.name === 'ax_policy_index');
  // What AX Admin pulled from shared servers; the catalogue is asked for once it is there.
  const [external, setExternal] = useState<Record<string, unknown>[] | null>(null);
  const [round, setRound] = useState(0);
  useEffect(() => {
    let live = true;
    void sharedServerItems().then((items) => { if (live) setExternal(items); }).catch(() => { if (live) setExternal([]); });
    return () => { live = false; };
  }, [round]);
  const args = useMemo(() => (allowed && external !== null ? { action: 'shared', ...(external.length > 0 ? { external } : {}) } : null), [allowed, external]);
  const query = useQuery('ax_policy_index', args, { maxAgeMs: 30_000 });
  const catalog = useMemo(() => (query.result?.isError ? null : catalogFrom(query.result?.structuredContent)), [query.result]);
  const all = useMemo(() => itemsOf(catalog, kind), [catalog, kind]);
  const conflicts = useMemo(() => conflictsOf(catalog, kind), [catalog, kind]);
  const [route, setRoute] = useState<SharedRoute | 'all'>('all');
  const items = useMemo(() => byRoute(all, route), [all, route]);
  const counts = useMemo(() => routeCounts(all), [all]);
  const [lastVisit, setLastVisit] = useState<number | null>(null);
  const [open, setOpen] = useState<SharedItem | null>(null);
  const [conflict, setConflict] = useState<SharedConflict | null>(null);
  const [sources, setSources] = useState(false);
  const [note, setNote] = useState<{ kind: 'ok' | 'err'; text: string } | null>(null);
  const n = NAMES[kind];
  const { refetch } = query;
  const reload = useCallback(() => { setRound((r) => r + 1); void refetch(); }, [refetch]);

  useEffect(() => {
    setLastVisit(takeVisit(storage(), `ax-admin.shared-policy.${connection.id}.${kind}`, Date.now()));
  }, [connection.id, kind]);

  if (!allowed || (!query.loading && external !== null && catalog === null)) return null;
  const fresh = all.filter((item) => isNew(item, lastVisit)).length;
  const colleagues = all.filter((item) => item.byColleague).length;
  const empty = catalog !== null && all.length === 0 && conflicts.length === 0;

  return (
    <PageCard
      className="shared-policy"
      title="Shared with you"
      description={`${n.Many} colleagues share through the repository, a shared global location (a synced folder or team repo) or a shared ax server. A shared one is read-only until you adopt it.`}
      actions={(
        <div className="shared-policy-stats">
          <Badge icon="files" label={`${all.length} ${all.length === 1 ? n.one : n.many}`} />
          {colleagues > 0 && <Badge icon="organization" label={`${colleagues} from colleagues`} tone="info" />}
          {fresh > 0 && <Badge icon="sparkle" label={`${fresh} new since your last visit`} tone="ok" />}
          {conflicts.length > 0 && <Badge icon="warning" label={`${conflicts.length} ${conflicts.length === 1 ? 'conflict' : 'conflicts'}`} tone="warn" />}
          <button type="button" className="btn btn-secondary btn-sm" onClick={() => setSources(true)} data-testid="shared-sources-open"><Icon name="settings-gear" /> Sources</button>
        </div>
      )}
      body
    >
      {note && <div className={`settings-toast settings-toast--${note.kind}`} role={note.kind === 'err' ? 'alert' : 'status'}>{note.text}</div>}
      <div className="shared-routes" role="group" aria-label="Where from">
        {ROUTES.map((r) => (
          <button key={r.id} type="button" className={`shared-route${route === r.id ? ' is-on' : ''}`} aria-pressed={route === r.id} onClick={() => setRoute(r.id)}>
            {r.id !== 'all' && <Icon name={ROUTE_ICON[r.id]} />} {r.label} <span className="shared-route-count">{counts[r.id]}</span>
          </button>
        ))}
      </div>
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
      {query.loading && !catalog ? <p className="hint">Reading what is shared…</p> : empty ? (
        <p className="hint">Nothing shared yet. Colleagues share through the repository's agent folders; add a shared folder, team repo or ax server under Sources.</p>
      ) : items.length === 0 ? <p className="hint">Nothing from {ROUTES.find((r) => r.id === route)?.label.toLowerCase()}.</p> : (
        <VirtualItems items={items} what={n.many} estimate={56}>{(shown) => (
          <ul className="shared-list" aria-label={`Shared ${n.many}`}>
            {shown.map((item) => {
              const clash = conflictFor(conflicts, item);
              return (
                <li key={`${item.route}:${item.sourceId ?? ''}:${item.path}`}>
                  <button type="button" className="shared-row" onClick={() => setOpen(item)} aria-label={[item.id, routeLabel(item), ownerLabel(item), item.formatLabel].filter(Boolean).join(', ')}>
                    <span className="shared-row-main">
                      <span className="shared-row-title">
                        <strong>{item.id}</strong>
                        {isNew(item, lastVisit) && <span className="shared-new">New since your last visit</span>}
                      </span>
                      <span className="shared-row-path">{item.path}</span>
                    </span>
                    <span className="shared-row-chips">
                      <Badge icon={ROUTE_ICON[item.route]} label={routeLabel(item)} tone={item.route === 'repo' ? undefined : 'info'} />
                      {ownerLabel(item) && <Badge icon={item.shared ? (item.byColleague ? 'person' : 'account') : 'lock'} label={ownerLabel(item)} tone={item.byColleague ? 'info' : 'muted'} />}
                      <Badge icon="file-code" label={item.formatLabel} />
                      {item.sameAsLocal && <Badge icon="check" label="In use" tone="ok" />}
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
      {open && (
        <SharedItemBlade
          item={open}
          conflict={conflictFor(conflicts, open)}
          adopt={canAdopt(open) ? async (overwrite) => {
            const call = adoptArgs(open, external ?? [], overwrite);
            if (!call) throw new Error('The text of this item is not in the cache; sync the server first.');
            const result = await callTool(connection.id, 'ax_policy_index', call);
            if (result.isError) throw new Error(result.text || 'Adopting failed');
            return (result.structuredContent ?? {}) as AdoptAnswer;
          } : null}
          onAdopted={(path) => { setOpen(null); setNote({ kind: 'ok', text: `${open.id} adopted into ${path}. It is in use in this project now.` }); reload(); }}
          onCompare={(c) => { setOpen(null); setConflict(c); }}
          onClose={() => setOpen(null)}
        />
      )}
      {conflict && <ConflictBlade conflict={conflict} onClose={() => setConflict(null)} />}
      {sources && <SharedSourcesBlade catalogSources={catalog?.sources ?? []} onChanged={reload} onClose={() => setSources(false)} />}
    </PageCard>
  );
}

interface AdoptAnswer { state?: string; path?: string; current?: string }

function SharedItemBlade({ item, conflict, adopt, onAdopted, onCompare, onClose }: {
  item: SharedItem;
  conflict: SharedConflict | null;
  adopt: ((overwrite: boolean) => Promise<AdoptAnswer>) | null;
  onAdopted: (path: string) => void;
  onCompare: (c: SharedConflict) => void;
  onClose: () => void;
}) {
  const lines = mappedLines(item);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [replace, setReplace] = useState<{ path: string; current: string } | null>(null);
  const run = async (overwrite: boolean) => {
    if (!adopt) return;
    setBusy(true);
    setProblem(null);
    try {
      const answer = await adopt(overwrite);
      if (answer.state === 'exists') { setReplace({ path: answer.path ?? '', current: answer.current ?? '' }); return; }
      setReplace(null);
      onAdopted(answer.path ?? '');
    } catch (e) {
      setProblem(describe(e));
    } finally {
      setBusy(false);
    }
  };
  const now = Date.now();
  return (
    <Blade
      title={item.id}
      subtitle={item.description || item.path}
      meta={(
        <>
          <Badge icon={ROUTE_ICON[item.route]} label={routeLabel(item)} tone={item.route === 'repo' ? undefined : 'info'} />
          {ownerLabel(item) && <Badge icon={item.byColleague ? 'person' : 'account'} label={ownerLabel(item)} tone={item.byColleague ? 'info' : 'muted'} />}
          {item.sameAsLocal && <Badge icon="check" label="In use" tone="ok" />}
          <Badge icon="file-code" label={item.formatLabel} />
          {!item.maps && <Badge icon="eye" label="Read-only" tone="muted" />}
        </>
      )}
      testId="shared-item-blade"
      onClose={onClose}
      footer={(close) => (
        <>
          {problem && <span className="settings-toast settings-toast--err" role="alert">{problem}</span>}
          {conflict && <button type="button" className="btn btn-secondary" onClick={() => onCompare(conflict)}><Icon name="git-compare" /> Compare with the other version</button>}
          {adopt && <button type="button" className="btn btn-secondary" disabled={busy} onClick={() => void run(false)} data-testid="shared-adopt"><Icon name="cloud-download" /> {busy ? 'Adopting…' : 'Adopt into this project'}</button>}
          <button type="button" className="btn" onClick={close}>Close</button>
        </>
      )}
    >
      <div className="shared-blade">
        <dl className="shared-facts">
          <dt>Came from</dt><dd>{item.route === 'repo' ? 'This repository' : item.route === 'global' ? <>The shared global location <strong>{item.sourceName}</strong>{item.sourceLocation ? <> in <code>{item.sourceLocation}</code></> : null}</> : <>The shared ax server <strong>{item.sourceName}</strong>{item.sourceLocation ? <> at <code>{item.sourceLocation}</code></> : null}</>}</dd>
          <dt>File</dt><dd><code>{item.path}</code></dd>
          <dt>Format</dt><dd>{item.formatLabel}</dd>
          {item.route === 'repo'
            ? <><dt>Shared</dt><dd>{item.shared ? 'Committed to git: everyone who pulls has it' : 'Only on this computer: not committed'}</dd></>
            : <><dt>Last synced</dt><dd>{syncedText(item.syncedAt, now)}</dd></>}
          <dt>In this project</dt><dd>{item.sameAsLocal ? 'In use: the same text as the policy ax uses now' : item.route === 'repo' ? 'Part of the repository' : 'Not in use: read-only until you adopt it'}</dd>
          {item.author && <><dt>Last change</dt><dd>{item.author}{item.date ? `, ${dateText(item.date)}` : ''}{item.commit ? ` — ${shortCommit(item.commit)}` : ''}{item.subject ? ` “${item.subject}”` : ''}</dd></>}
        </dl>
        {item.readOnlyReason
          ? <p className="settings-toast settings-toast--warn" role="note"><Icon name="eye" /> Shown read-only: {item.readOnlyReason}.</p>
          : <p className="hint">Maps one to one onto an ax {item.kind}{lines.length > 0 ? ':' : '.'}</p>}
        {!item.readOnlyReason && lines.length > 0 && <Code text={lines.join('\n')} language="yaml" copy={false} />}
        <h3 className="shared-blade-head">Text</h3>
        <Code text={item.body || '(empty)'} language={language(item)} />
      </div>
      {replace && (
        <ConfirmDialog
          title={`Replace ${replace.path}?`}
          message={`The project already has ${replace.path} with another text. Adopting replaces it with the shared ${item.kind}; the current text is in git history only if it was committed.`}
          confirmLabel="Replace it"
          busy={busy}
          onConfirm={() => void run(true)}
          onCancel={() => setReplace(null)}
        />
      )}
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
      <p className="hint">Ax does not choose between these. The one marked In effect is what agents get now, by precedence: ax's own policy, then the repository (committed before personal), then a shared global location, then a shared server. Keep one by editing or removing the other, or adopt a shared one.</p>
      <div className="shared-compare">
        {conflict.sides.map((side) => (
          <section key={`${side.path}:${side.label}`} className="shared-compare-side" aria-label={side.label}>
            <h3>{side.label} {side.inEffect && <Badge icon="check" label="In effect" tone="ok" />}</h3>
            <p className="shared-row-path">{side.path}{side.date ? ` · ${dateText(side.date)}` : ''}{side.commit ? ` · ${shortCommit(side.commit)}` : ''}</p>
            <Code text={side.body || '(empty)'} language={side.path.endsWith('.toml') ? 'toml' : 'markdown'} />
          </section>
        ))}
      </div>
    </Blade>
  );
}
