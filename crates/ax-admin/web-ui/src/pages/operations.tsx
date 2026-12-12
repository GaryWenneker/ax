import { useCallback, useEffect, useRef, useState, useSyncExternalStore, type ReactNode } from 'react';
import { ApiError, callTool, type Tool } from '../api';
import { useActiveConnection } from '../activeConnection';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import ToolResultView from '../components/ToolResult';
import { configuredBySource, exclusionCount, exclusionsFrom, ignoreKindLabel, shortIgnorePath, type Exclusions } from '../exclusionsModel';
import { ago } from '../memoryModel';
import { removedItems, removedSummary, type RemovedItem } from '../policyHistoryModel';
import { bytes, indexStatsFrom, outcomeLine, runOutcomeFrom, type RunOutcome } from '../statsModel';
import { useQuery, useToast } from '../store/hooks';
import CountUp from '../ui/CountUp';
import Icon from '../ui/Icon';
import { PageCard, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';
import { useTool, type ToolState } from '../useTool';
import { CHANGING_TOOLS } from './management';
import { FreshnessPill, useNow } from './stats';
import '../styles/pages/environment.css';
import { VirtualItems } from '../ui/VirtualList';
import { UI_LOCALE } from '../locale.ts';

// ---------- Runs of this browser session ----------

interface Run {
  id: string;
  tool: string;
  title: string;
  startedAt: number;
  endedAt: number;
  ok: boolean;
  line: string;
}

const HISTORY_LIMIT = 40;
const runsKey = (connection: string) => `ax-admin:operation-runs:${connection}`;
const runCache = new Map<string, Run[]>();
const runListeners = new Set<() => void>();

function isRun(v: unknown): v is Run {
  if (!v || typeof v !== 'object') return false;
  const r = v as Record<string, unknown>;
  return typeof r.id === 'string' && typeof r.tool === 'string' && typeof r.title === 'string'
    && typeof r.startedAt === 'number' && typeof r.endedAt === 'number' && typeof r.ok === 'boolean' && typeof r.line === 'string';
}

function readRuns(connection: string): Run[] {
  const cached = runCache.get(connection);
  if (cached) return cached;
  let runs: Run[] = [];
  try {
    const raw = window.sessionStorage.getItem(runsKey(connection));
    const parsed: unknown = raw ? JSON.parse(raw) : [];
    runs = Array.isArray(parsed) ? parsed.filter(isRun) : [];
  } catch {
    runs = [];
  }
  runCache.set(connection, runs);
  return runs;
}

function writeRuns(connection: string, runs: Run[]) {
  runCache.set(connection, runs);
  try {
    window.sessionStorage.setItem(runsKey(connection), JSON.stringify(runs));
  } catch {
    // Blocked storage: the runs still show until the page reloads.
  }
  for (const listener of runListeners) listener();
}

const subscribeRuns = (listener: () => void) => {
  runListeners.add(listener);
  return () => { runListeners.delete(listener); };
};

function useRuns(connection: string): Run[] {
  return useSyncExternalStore(subscribeRuns, () => readRuns(connection));
}

// ---------- One operation ----------

const NO_ARGS: Record<string, unknown> = {};
const REBUILD = { force: true };

function elapsed(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  return s < 60 ? `${s}s` : `${Math.floor(s / 60)}m ${String(s % 60).padStart(2, '0')}s`;
}

function shownMs(ms: number | null): string {
  if (ms === null) return '–';
  return ms >= 1000 ? `${(ms / 1000).toFixed(1)} s` : `${ms} ms`;
}

function OutcomeFigures({ outcome, clientMs }: { outcome: RunOutcome; clientMs: number | null }) {
  return (
    <div className="env-op-figures">
      {outcome.filesIndexed !== null && <span className="figure"><span className="figure-value num"><CountUp value={outcome.filesIndexed} duration={600} /></span><span className="figure-label">{outcome.filesIndexed === 1 ? 'file indexed' : 'files indexed'}</span></span>}
      {outcome.rulesIndexed !== null && <span className="figure"><span className="figure-value num"><CountUp value={outcome.rulesIndexed} duration={600} /></span><span className="figure-label">rules</span></span>}
      {outcome.skillsIndexed !== null && <span className="figure"><span className="figure-value num"><CountUp value={outcome.skillsIndexed} duration={600} /></span><span className="figure-label">skills</span></span>}
      <span className="figure"><span className="figure-value num">{shownMs(outcome.durationMs ?? clientMs)}</span><span className="figure-label">{outcome.durationMs !== null ? 'server time' : 'round trip'}</span></span>
    </div>
  );
}

function Operation({ tool, title, about, icon, args = NO_ARGS, button, runs, onFinished }: {
  tool: string;
  title: string;
  about: string;
  icon: string;
  args?: Record<string, unknown>;
  button: string;
  runs: readonly Run[];
  onFinished: () => void;
}) {
  const connection = useActiveConnection();
  const { state, run } = useTool();
  const [asking, setAsking] = useState(false);
  const started = useRef<number | null>(null);
  const [clientMs, setClientMs] = useState<number | null>(null);
  const [tick, setTick] = useState(0);
  const loading = state.status === 'loading';

  // A running clock while the operation runs.
  useEffect(() => {
    if (!loading) return undefined;
    const timer = window.setInterval(() => setTick(Date.now()), 250);
    return () => window.clearInterval(timer);
  }, [loading]);

  // Each finished run goes into this session's history once.
  useEffect(() => {
    if (state.status !== 'done' && state.status !== 'error') return;
    const at = started.current;
    if (at === null) return;
    started.current = null;
    const endedAt = Date.now();
    setClientMs(endedAt - at);
    const ok = state.status === 'done' && !state.result.isError;
    const line = state.status === 'done'
      ? outcomeLine(runOutcomeFrom(state.result.structuredContent, state.result.text)) || (state.result.isError ? 'The server reported an error.' : 'Done.')
      : state.message;
    writeRuns(connection.id, [
      { id: `${tool}-${at}`, tool, title, startedAt: at, endedAt, ok, line },
      ...readRuns(connection.id),
    ].slice(0, HISTORY_LIMIT));
    onFinished();
  }, [state, connection.id, tool, title, onFinished]);

  const last = runs.find((r) => r.tool === tool) ?? null;
  const outcome = state.status === 'done' ? runOutcomeFrom(state.result.structuredContent, state.result.text) : null;
  const phase = loading ? 'running' : state.status === 'error' || (state.status === 'done' && state.result.isError) ? 'failed' : state.status === 'done' ? 'done' : 'idle';
  const now = tick || Date.now();

  return (
    <section className={`env-op env-op--${phase}`} aria-label={title} aria-busy={loading}>
      <div className="env-op-head">
        <span className="env-op-icon" aria-hidden="true"><Icon name={icon} className={loading ? 'env-spin' : ''} /></span>
        <div className="env-op-text">
          <h3 className="env-op-title">{title}</h3>
          <p className="env-op-about">{about}</p>
        </div>
        <span className="env-op-state">
          {phase === 'running' ? <Badge icon="loading" label="running" tone="info" />
            : phase === 'failed' ? <Badge icon="error" label="failed" tone="danger" />
              : phase === 'done' ? <Badge icon="pass" label="done" tone="ok" />
                : last ? <Badge icon={last.ok ? 'history' : 'warning'} label={last.ok ? 'ran earlier' : 'failed earlier'} tone={last.ok ? undefined : 'warn'} />
                  : <Badge icon="circle-large-outline" label="not run yet" />}
        </span>
      </div>

      <p className="env-op-last">
        {last ? (
          <>
            <span className={`env-op-last-dot${last.ok ? '' : ' env-op-last-dot--failed'}`} aria-hidden="true" />
            Last run <span title={new Date(last.endedAt).toLocaleString(UI_LOCALE)}>{ago(last.endedAt) || 'just now'}</span>: {last.line}
          </>
        ) : 'Not run from this browser session.'}
      </p>

      {loading && (
        <div className="env-op-progress" role="status" aria-live="polite">
          <span className="env-progress" aria-hidden="true"><span /></span>
          <span className="env-op-progress-text">
            <span>{state.label ?? `${title} is running…`}</span>
            <span className="mono num">{started.current !== null ? elapsed(now - started.current) : ''}</span>
          </span>
        </div>
      )}

      {outcome && !(state.status === 'done' && state.result.isError) && <OutcomeFigures outcome={outcome} clientMs={clientMs} />}

      {/* The answer itself; hidden while running so only the progress shows. */}
      {!loading && <ToolResultView state={state as ToolState} />}

      <div className="admin-actions env-op-actions">
        {/* Stays focusable while running, so focus returning from the question has a place to land. */}
        <button type="button" className="btn" aria-disabled={loading} onClick={() => { if (!loading) setAsking(true); }}>
          <Icon name={icon} /> {button}
        </button>
        {tool === 'ax_index' && <span className="hint env-op-warn"><Icon name="warning" /> Clears the index first</span>}
      </div>

      {asking && (
        <ConfirmDialog
          title={`${title} on ${connection.name}?`}
          message={CHANGING_TOOLS[tool] ?? about}
          confirmLabel={`${button} on ${connection.name}`}
          onCancel={() => setAsking(false)}
          onConfirm={() => {
            setAsking(false);
            started.current = Date.now();
            setTick(started.current);
            setClientMs(null);
            void run(tool, args, `${title} is running on ${connection.name}. This can take minutes on a large project.`);
          }}
        />
      )}
    </section>
  );
}

// ---------- What the index leaves out ----------

const EXCLUSIONS = { action: 'exclusions' };

function Chips({ items, mono = true }: { items: readonly string[]; mono?: boolean }) {
  return (
    <VirtualItems items={items} what="items">{(shown) => (<ul className="chip-list env-excl-chips">
      {shown.map((item) => <li key={item} className={`chip${mono ? ' mono' : ''}`}>{item}</li>)}
    </ul>)}</VirtualItems>
  );
}

function ExclusionGroup({ icon, title, hint, children }: { icon: string; title: string; hint?: string; children: ReactNode }) {
  return (
    <section className="env-excl-group" aria-label={title}>
      <h4 className="env-excl-title"><Icon name={icon} /> {title}{hint && <span className="hint env-excl-hint">{hint}</span>}</h4>
      {children}
    </section>
  );
}

function ExclusionsBody({ e }: { e: Exclusions }) {
  const groups = configuredBySource(e.configured);
  const ignoreFiles = e.gitignore.files;
  return (
    <div className="card-body env-excl">
      <ExclusionGroup icon="circle-slash" title="Always skipped" hint="Built in, at any depth">
        <Chips items={e.builtin} />
        <p className="hint env-excl-line">Every other folder or file whose name starts with a dot is skipped too.</p>
      </ExclusionGroup>

      <ExclusionGroup icon="settings-gear" title="Your settings" hint="exclude patterns, gitignore syntax">
        {groups.length === 0 ? <p className="hint env-excl-line">No exclude patterns set.</p> : groups.map((g) => (
          <div key={g.source} className="env-excl-source">
            <span className="env-excl-file mono">{g.source} <span className="hint">→ {g.key}</span></span>
            <Chips items={g.patterns} />
          </div>
        ))}
      </ExclusionGroup>

      <ExclusionGroup icon="source-control" title="Git ignore" hint={e.gitignore.enabled ? 'on' : 'off: not a git repository'}>
        {ignoreFiles.length === 0 ? <p className="hint env-excl-line">{e.gitignore.enabled ? 'No ignore files with patterns at the root.' : 'Only .ignore files apply outside a git repository.'}</p> : ignoreFiles.map((f) => (
          <details key={f.path} className="env-excl-source">
            <summary>
              <span className="env-excl-file mono" title={f.path}>{shortIgnorePath(f.path, e.gitignore.gitRoot)}</span>
              <span className="hint">{ignoreKindLabel(f.kind)} · {f.patterns.length}{f.truncated ? '+' : ''} {f.patterns.length === 1 ? 'pattern' : 'patterns'}</span>
            </summary>
            {f.patterns.length > 0 && <Chips items={f.patterns} />}
          </details>
        ))}
        {e.gitignore.enabled && <p className="hint env-excl-line">.gitignore files in subfolders apply as well.</p>}
      </ExclusionGroup>

      {e.dotDirsIndexed.length > 0 && (
        <ExclusionGroup icon="eye" title="Dot folders that are indexed">
          <Chips items={e.dotDirsIndexed} />
        </ExclusionGroup>
      )}

      <p className="env-excl-howto">
        <Icon name="info" /> To leave more out, add patterns to <code>exclude</code> in <code>ax.json</code> at the project root, or to <code>index.exclude</code> in <code>~/.ax/config.json</code> for every project. Both lists are combined. Sync or rebuild afterwards.
      </p>
    </div>
  );
}

function ExclusionsCard() {
  const q = useQuery('ax_files', EXCLUSIONS, { maxAgeMs: 60_000 });
  const e = q.result ? exclusionsFrom(q.result.structuredContent) : null;
  return (
    <PageCard
      title="Excluded from the index"
      description={e ? `${exclusionCount(e)} rules leave folders and files out of the index.` : 'Folders and patterns the index skips, and why.'}
      className="env-excl-card"
    >
      {q.loading ? <Skeleton lines={4} /> : !e ? (
        <PageEmpty title="The exclusions could not be read"><span className="hint">{q.error || 'This environment does not report them yet; it needs a newer ax.'}</span></PageEmpty>
      ) : <ExclusionsBody e={e} />}
    </PageCard>
  );
}

// ---------- Removed policy ----------

/**
 * The bundled rules and skills that were removed from the project, each with a
 * way back: `ax_policy_index` with `history` and `restore`. An environment
 * that does not offer these remotely shows no card.
 */
function RemovedPolicyCard({ onRestored }: { onRestored: () => void }) {
  const connection = useActiveConnection();
  const { id: connectionId, changed: connectionChanged } = connection;
  const toast = useToast();
  const now = useNow(60_000);
  const [items, setItems] = useState<RemovedItem[] | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [ask, setAsk] = useState<RemovedItem | null>(null);

  const read = useCallback(async () => {
    try {
      const result = await callTool(connectionId, 'ax_policy_index', { action: 'history' });
      setItems(result.isError ? null : removedItems(result.structuredContent));
    } catch {
      // An older environment refuses the action: there is nothing to show.
      setItems(null);
    }
  }, [connectionId]);
  useEffect(() => { void read(); }, [read]);

  const restore = async (item: RemovedItem) => {
    setBusy(item.id);
    setError(null);
    try {
      const result = await callTool(connectionId, 'ax_policy_index', { action: 'restore', id: item.id });
      if (result.isError) {
        setError(result.text || `${item.name} could not be restored.`);
        return;
      }
      // The file is back; a reload gives it to the agents.
      const reload = await callTool(connectionId, 'ax_policy_index', {});
      if (reload.isError) setError(`${item.name} is restored, but the policy reload failed: ${reload.text}. Use Reload policy.`);
      else toast('ok', `The ${item.kind} ${item.name} is restored on ${connection.name}.`);
      onRestored();
    } catch (e) {
      if (e instanceof ApiError && e.code === 'connection_changed') {
        connectionChanged('Another window switched ax-admin to a different environment, so this page now shows that one. Nothing was restored.');
        return;
      }
      setError(e instanceof Error ? e.message : 'The call failed.');
    } finally {
      setBusy(null);
      await read();
    }
  };

  if (!items) return null;
  return (
    <PageCard title="Removed policy" description={removedSummary(items)} className="env-removed-card">
      {error && <div className="card-body"><p className="hint" role="alert"><Icon name="error" /> {error}</p></div>}
      {items.length > 0 && (
        <VirtualItems items={items} what="items">{(shown) => (<ul className="env-removed" data-testid="removed-policy">
          {shown.map((item) => (
            <li key={`${item.kind}:${item.id}`} className="env-removed-row">
              <Badge icon={item.kind === 'rule' ? 'law' : 'mortar-board'} label={item.kind} />
              <span className="env-removed-name mono">{item.name}</span>
              <span className="hint" title={item.at ? new Date(item.at).toLocaleString(UI_LOCALE) : undefined}>{item.at ? `removed ${ago(item.at, now)}` : 'removed'}</span>
              <button type="button" className="btn btn-subtle" disabled={busy !== null} aria-label={`Restore the ${item.kind} ${item.name}`} onClick={() => setAsk(item)}>{busy === item.id ? 'Restoring…' : 'Restore'}</button>
            </li>
          ))}
        </ul>)}</VirtualItems>
      )}
      {ask && (
        <ConfirmDialog
          title={`Restore the ${ask.kind} ${ask.name}?`}
          message={`Ax writes the ${ask.kind} that came with it back into the policy files of ${connection.name} and reloads the policy. Every agent that connects to this project receives it again.`}
          confirmLabel="Restore"
          onCancel={() => setAsk(null)}
          onConfirm={() => { const item = ask; setAsk(null); void restore(item); }}
        />
      )}
    </PageCard>
  );
}

// ---------- The page ----------

/** Sync, rebuild and reload policy, each asked first, with the index status and this session's runs beside them. */
export function OperationsPage({ tools }: { tools: readonly Tool[] }) {
  const connection = useActiveConnection();
  const has = (name: string) => tools.some((t) => t.name === name);
  const statusQ = useQuery('ax_status', has('ax_status') ? NO_ARGS : null, { maxAgeMs: 10_000, refreshMs: 20_000 });
  const stats = statusQ.result ? indexStatsFrom(statusQ.result.structuredContent, statusQ.result.text) : null;
  const runs = useRuns(connection.id);
  const now = useNow(15_000);
  const { refetch } = statusQ;
  const onFinished = useCallback(() => { void refetch(); }, [refetch]);
  const anyOperation = has('ax_sync') || has('ax_index') || has('ax_policy_index');

  return (
    <PageShell className="page--wide env-page">
      <PageHero
        eyebrow="System"
        title="Index & sync"
        subtitle={`Keeps the index of ${connection.name} current. Every operation asks first and runs on the environment; one runs at a time per project and a second one waits.`}
        actions={stats ? <FreshnessPill stats={stats} now={now} /> : undefined}
      />

      <div className="env-ops-layout">
        <div className="env-ops">
          {!anyOperation && <PageCard><PageEmpty title="This connection cannot change the index" /></PageCard>}
          {has('ax_sync') && <Operation tool="ax_sync" title="Sync" icon="sync" about="Re-indexes only the files that changed since the last run. Quick, and safe to run at any time." button="Sync" runs={runs} onFinished={onFinished} />}
          {has('ax_index') && <Operation tool="ax_index" title="Rebuild index" icon="debug-restart" about="Clears the index and indexes every file again. Use it when results look wrong or after a large move." args={REBUILD} button="Rebuild" runs={runs} onFinished={onFinished} />}
          {has('ax_policy_index') && <Operation tool="ax_policy_index" title="Reload policy" icon="law" about="Reads rules and skills from the project's policy files into the environment." button="Reload" runs={runs} onFinished={onFinished} />}
          {has('ax_policy_index') && <RemovedPolicyCard onRestored={onFinished} />}
          {has('ax_files') && <ExclusionsCard />}
        </div>

        <aside className="env-ops-side">
          {has('ax_status') && (
            <PageCard title="Index status" description={statusQ.refreshing ? 'Refreshing…' : 'Refreshes on its own and after each run.'}>
              {statusQ.loading ? <Skeleton lines={4} /> : !stats ? (
                <PageEmpty title="The index status could not be read"><span className="hint">{statusQ.result?.text || statusQ.error}</span></PageEmpty>
              ) : (
                <div className="card-body env-status">
                  <div className="figures">
                    <span className="figure"><span className="figure-value num"><CountUp value={stats.files} /></span><span className="figure-label">files</span></span>
                    <span className="figure"><span className="figure-value num"><CountUp value={stats.nodes} /></span><span className="figure-label">symbols</span></span>
                    <span className="figure"><span className="figure-value num"><CountUp value={stats.edges} /></span><span className="figure-label">links</span></span>
                  </div>
                  <dl className="env-status-list">
                    <dt>Last write</dt><dd title={stats.lastUpdated ? new Date(stats.lastUpdated).toLocaleString(UI_LOCALE) : undefined}>{stats.lastUpdated ? ago(stats.lastUpdated, now) : 'never'}</dd>
                    <dt>Waiting</dt><dd>{stats.pending.length === 0 ? 'nothing' : `${stats.pending.length} ${stats.pending.length === 1 ? 'file' : 'files'}${stats.pending.some((p) => p.indexing) ? ', indexing' : ''}`}</dd>
                    <dt>Database</dt><dd>{bytes(stats.dbSizeBytes)}</dd>
                    {stats.policy && <><dt>Policy</dt><dd>{stats.policy.rules} rules · {stats.policy.skills} skills{stats.policy.indexed ? '' : ' (not indexed)'}</dd></>}
                    {stats.integrity?.ok === false && <><dt>Database check</dt><dd className="danger-text">incident recorded{stats.integrity.message ? `: ${stats.integrity.message}` : ''}</dd></>}
                  </dl>
                </div>
              )}
            </PageCard>
          )}

          <PageCard
            title="Recent runs"
            description="From this browser session, newest first."
            actions={runs.length > 0 ? <button type="button" className="btn btn-subtle btn-sm" onClick={() => writeRuns(connection.id, [])}>Clear</button> : undefined}
          >
            {runs.length === 0 ? (
              <PageEmpty title="Nothing ran yet"><span className="hint">Runs you start here are listed until you close this tab.</span></PageEmpty>
            ) : (
              <VirtualItems items={runs} what="runs">{(shown) => (<ol className="env-runs">
                {shown.map((r, index) => (
                  <li key={r.id} className={`env-run${r.ok ? '' : ' env-run--failed'}`} style={{ animationDelay: `${Math.min(index, 10) * 30}ms` }}>
                    <span className="env-run-dot" aria-label={r.ok ? 'succeeded' : 'failed'} role="img" />
                    <span className="env-run-main">
                      <span className="env-run-title">{r.title}</span>
                      <span className="env-run-line">{r.line}</span>
                    </span>
                    <span className="env-run-when mono" title={new Date(r.startedAt).toLocaleString(UI_LOCALE)}>
                      {ago(r.endedAt, now) || 'just now'}
                      <span className="hint">{elapsed(r.endedAt - r.startedAt)}</span>
                    </span>
                  </li>
                ))}
              </ol>)}</VirtualItems>
            )}
          </PageCard>
        </aside>
      </div>
    </PageShell>
  );
}
