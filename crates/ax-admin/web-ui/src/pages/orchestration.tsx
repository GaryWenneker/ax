import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import Code from '../components/Code';
import type { BulkAction } from '../components/BulkBar';
import DataTable, { type DataColumn } from '../components/DataTable';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import Badge from '../components/Badge';
import { Frame } from '../components/cards';
import ConfirmDialog from '../components/ConfirmDialog';
import { ErrorState, QueryView } from '../components/QueryView';
import {
  CANCELLABLE_RUN_STATES, agentRows, hostDegraded, CAPABILITY_STATES, capabilityLabel, cost, mergeLogs, nextRunCall, nextUpcoming, runRows, RUN_STATES, runsPageOf,
  restoredAsLoading, scheduleContextOf, truthfulScheduleStatus, upcomingPassed, sourceLink, stateTone, upcomingInWeek, upcomingOf, vendorRows, viewerZone, when, workerHost, workflowRows, workflowRunRows,
  type Cell, type LogLine, type Row, type Unplanned, type UpcomingTime, unaskedText, unplannedText,
} from '../orchestrationModel';
import { auditRows, budgetView, healthRows, LIMIT_PERIODS, LIMIT_SCOPES, limitBody, limitForm, limitName, overviewFacts, removeBody, replayable, runDetailFacts, runsFilterOf, runsFilterProblem, runsQueryArgs, NO_RUNS_FILTER, type RunsFilter, scopeNeedsTarget, workflowsItemOf, type BudgetUsageRow, type LimitForm, type ScopedLimit } from '../orchestrationPagesModel';
import { useNavigation, useQuery, useStore, useToast, type Query } from '../store/hooks';
import Dialog from '../ui/Dialog';
import { returnWhenEnabled } from '../ui/focusKeeper';
import { EmptyState, HelpNote, PageCard, Skeleton, StatTile, StatTiles, Unknown } from '../ui/Layout';
import Blade from '../ui/Blade';
import Codicon from '../ui/Icon';
import { FormField, FormGrid, FormSection } from '../ui/Form';
import { useOnce } from '../useOnce';
import { failureOf, staleNote, stateOf } from '../viewState';
import { SAVE_WAIT, StartDialog, WorkflowEditor } from './orchestrationEditors';
import { WorkflowRunView } from './workflowRunView';
import { shownWorkflow, type Problem } from '../workflowDesign';
import { VirtualItems } from '../ui/VirtualList';
import { useHeldPin, useRangeSource } from '../ui/VirtualList';
import { UI_LOCALE } from '../locale.ts';
import '../styles/pages/orchestration.css';

const TOOL = 'ax_orchestration';

export function State({ value }: { value: Cell | undefined }) {
  const state = typeof value === 'string' ? value : '';
  return <Badge icon="circle-filled" label={state.replace(/_/g, ' ') || '-'} tone={stateTone(state)} />;
}

/**
 * Runs one changing action, says what happened, and reloads the lists.
 * Success is said only when the environment did not refuse (SPEC-07 U3).
 */
export function useAction() {
  const connection = useActiveConnection();
  const store = useStore();
  const toast = useToast();
  return useCallback(async (args: Record<string, unknown>): Promise<boolean> => {
    try {
      const result = await callTool(connection.id, TOOL, args);
      if (result.isError) throw new Error(result.text || 'The environment refused the change');
      toast('ok', result.text || 'Done');
      store.invalidate([TOOL]);
      return true;
    } catch (e) {
      toast('err', e instanceof Error ? e.message : 'The change was refused');
      // A refusal can be stored too (a refused fire is the schedule's last fire, SPEC-09 C7): read the lists again.
      store.invalidate([TOOL]);
      return false;
    }
  }, [connection.id, store, toast]);
}

interface Confirm {
  title: string;
  message: string;
  confirmLabel: string;
}

/**
 * One action button. It runs once at a time (busy and disabled while the call
 * is in flight) and, with `confirm`, asks first (SPEC-07 U3). `of` names the
 * row for screen readers.
 */
export function Act({ label, of, run, confirm, disabled = false, danger = false, icon }: { label: string; of?: string | undefined; run: () => Promise<unknown>; confirm?: Confirm | undefined; disabled?: boolean; danger?: boolean; icon?: string }) {
  const once = useOnce();
  const toast = useToast();
  const [asking, setAsking] = useState(false);
  const go = () => once.run(async () => { await run(); setAsking(false); });
  // The question belongs to its row: when a read no longer offers this action (the run ended, the row was
  // deleted elsewhere), the button and its open question go with it. That is said, never silent (fix batch
  // 11, part C); a confirmed action already on its way goes on and says its own outcome. The focus then
  // stays on the row's card (installFocusKeeper), not on <body>.
  const open = useRef({ asking, busy: once.busy, title: confirm?.title ?? '', of: of ?? label, toast });
  open.current = { asking, busy: once.busy, title: confirm?.title ?? '', of: of ?? label, toast };
  useEffect(() => () => {
    const left = open.current;
    if (left.asking && !left.busy) left.toast('warn', unaskedText(left.of, left.title));
  }, []);
  return (
    <>
      <button type="button" className={`btn ${danger ? 'btn-subtle--remove' : 'btn-subtle'} btn-sm`} disabled={disabled || once.busy} aria-busy={once.busy}
        aria-label={of ? `${label} ${of}` : undefined}
        onClick={() => (confirm ? setAsking(true) : void go())}>
        {icon && <Codicon name={icon} />}{once.busy && !asking ? `${label}…` : label}
      </button>
      {confirm && asking && (
        <ConfirmDialog title={confirm.title} message={confirm.message} confirmLabel={confirm.confirmLabel}
          busy={once.busy} onConfirm={() => void go()} onCancel={() => setAsking(false)} />
      )}
    </>
  );
}

/** A list read: a refusal shows the server's text and Retry, never the empty text (SPEC-07 U1). */
export function Listing({ query, what, empty, rows, degraded = null, keepLastRead = false, children }: {
  query: ReturnType<typeof useQuery>;
  what: string;
  /** A string is said plainly; give an EmptyState for an icon and the action that fills the list. */
  empty: ReactNode;
  rows: (data: unknown) => readonly unknown[];
  /** Keep the last good list while a later poll fails (review 10-R10 A1): an open drawer stays. */
  keepLastRead?: boolean;
  /** Why the rows are shown but not acted on (SPEC-07 U2), or null. */
  degraded?: string | null;
  children: (data: unknown) => ReactNode;
}) {
  // Shown with rows, with none and with a failed read alike: what is started here would not run.
  return (
    <>
      {/* The line follows the list's own answer: not beside the off panel, even before the overview refreshes. */}
      {degraded && stateOf(query, {}).state !== 'disabled' && <p className="orch-degraded" role="status">{degraded}</p>}
      <QueryView query={query} what={what} empty={empty} keepLastRead={keepLastRead} options={{ isEmpty: (data) => rows(data).length === 0 }}>{children}</QueryView>
    </>
  );
}

/** SPEC-07 U2: with no service holding the lease, runs are recorded but not executed. */
export function useHostDegraded(): string | null {
  const overview = useQuery(TOOL, { action: 'overview' }, { refreshMs: 15_000 });
  return hostDegraded(overview.result && !overview.result.isError ? overview.result.structuredContent : null);
}


export const short = (id: string) => id.slice(0, 8);
export const time = (key: string) => (row: Row) => when(row[key] ?? null);

/** The kill switch: both ways ask first, and it runs once (SPEC-07 U3). */
function KillSwitch({ on }: { on: boolean }) {
  const act = useAction();
  return (
    <Act label={on ? 'Turn kill switch off' : 'Stop everything'} danger={!on} icon={on ? 'debug-start' : 'debug-stop'}
      run={() => act({ action: 'killSwitch', state: on ? 'off' : 'on' })}
      confirm={on
        ? { title: 'Turn the kill switch off?', message: 'Queued and scheduled runs start again.', confirmLabel: 'Turn it off' }
        : { title: 'Stop everything?', message: 'The kill switch stops every running run and starts no new one until it is turned off.', confirmLabel: 'Stop everything' }} />
  );
}

/** One upcoming time: the viewer's clock, the schedule's own clock, and a clock change in words; with its day, also when it fires. */
export function UpcomingItem({ time: at, compact = false, day }: { time: UpcomingTime; compact?: boolean; day?: string }) {
  return (
    <li className="orch-upcoming-item" data-schedule={at.scheduleId}>
      <span>{day && <>{day} </>}<strong>{at.viewerTime}</strong> <span className="hint">your time</span> <span className="mono">{at.scheduleId}</span></span>
      <span className="mono hint" title={at.utc}>{at.authoritative}</span>
      {at.dst && <span className="orch-dst"><Badge icon="warning" label={at.dst} tone="warn" /></span>}
      {!compact && <span className="hint">{day ? [at.trigger, at.policies].filter(Boolean).join(' · ') : at.policies}</span>}
    </li>
  );
}

const NEXT_RUNS = 10;

/**
 * Review 09-14: the enabled schedules whose fire times the server cannot work out (`unplanned` of
 * `scheduleUpcoming`), each named with why, as a status note beside the times that are listed. Nothing
 * when there are none, or from an older server that sends no such field.
 */
export function UnplannedNote({ unplanned }: { unplanned: readonly Unplanned[] }) {
  if (unplanned.length === 0) return null;
  return (
    <div className="orch-degraded" role="status" data-field="unplanned">
      <p>{unplanned.length === 1 ? 'One enabled schedule has no times listed here:' : `${unplanned.length} enabled schedules have no times listed here:`}</p>
      <VirtualItems items={unplanned} what="schedules">{(shown) => (<ul>{shown.map((u) => <li key={u.scheduleId}>{unplannedText(u)}</li>)}</ul>)}</VirtualItems>
    </div>
  );
}
const MINUTE_MS = 60_000;

/**
 * The one upcoming read (review 09-2 findings 2 to 4): `scheduleUpcoming` without from or to, so the
 * server answers its default window, now to seven days later, and the query key never changes. That
 * window always holds the seven days shown, except in a week whose clock goes back an hour (see
 * `upcomingInWeek`). It is asked again each minute while the tab is visible, and when the page or
 * the tab is shown again (pages stay mounted while hidden).
 */
const UPCOMING_ARGS = { action: 'scheduleUpcoming' } as const;

/**
 * The upcoming read and `now`, the minute clock the times are trimmed with (`upcomingInWeek`). The
 * clock is state, not part of the query, so a new minute is not a new read. A failed refresh is shown
 * as the failure (`stateOf`), never as the earlier answer.
 */
export function useUpcoming(): { query: Query; now: number } {
  const nav = useNavigation();
  const query = useQuery(TOOL, UPCOMING_ARGS, { refreshMs: MINUTE_MS });
  const { refetch } = query;
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!nav.active) return undefined;
    const tick = () => { if (document.visibilityState === 'visible') setNow(Date.now()); };
    const shown = () => { if (document.visibilityState === 'visible') { setNow(Date.now()); void refetch(); } };
    // Shown again: a read in flight (the first one included) is shared, not asked twice.
    shown();
    const timer = window.setInterval(tick, MINUTE_MS);
    document.addEventListener('visibilitychange', shown);
    return () => { window.clearInterval(timer); document.removeEventListener('visibilitychange', shown); };
  }, [nav.active, refetch]);
  // A restored answer whose times have all passed is loading until this read returns (review 09-3).
  const zone = viewerZone();
  return {
    query: restoredAsLoading(
      query,
      (data) => upcomingInWeek(upcomingOf(data).entries, now, zone).length === 0,
      (data) => upcomingPassed(upcomingOf(data).entries, now),
    ),
    now,
  };
}

/**
 * SPEC-09 09-E: the Overview's next runs from `scheduleUpcoming`, each in your time and on the
 * schedule's own clock with its description words. A failed read is an error with Try again, never empty.
 */
function NextRuns() {
  const { query, now } = useUpcoming();
  const zone = viewerZone();
  const shown = (data: unknown) => upcomingInWeek(upcomingOf(data).entries, now, zone);
  return (
    <PageCard title="Next scheduled runs" body description={`The next fire times of the enabled schedules in the coming seven days, in your zone (${zone}) and on each schedule's own clock.`}>
      <QueryView query={query} what="the next scheduled runs" lines={3} options={{ isEmpty: (data) => shown(data).length === 0 && upcomingOf(data).unplanned.length === 0 }}
        empty={<EmptyState icon="calendar" title="Nothing scheduled this week" compact
          action={<a className="btn btn-secondary btn-sm" href="#/agents/schedules">Open Schedules</a>}>No enabled schedule fires in the next seven days.</EmptyState>}>
        {(data) => (
          <>
            {/* Review 09-14: a schedule the server cannot plan is named; the listed times stay. */}
            <UnplannedNote unplanned={upcomingOf(data).unplanned} />
            {shown(data).length === 0 ? <p className="hint">No enabled schedule fires in the next seven days.</p> : (
              <ol className="orch-upcoming" aria-label="Next scheduled runs">
                {nextUpcoming(shown(data), NEXT_RUNS, zone).map((t) => <UpcomingItem key={t.key} time={t} day={t.day} />)}
              </ol>
            )}
          </>
        )}
      </QueryView>
    </PageCard>
  );
}

/** A figure as "1 (1 in workflows)" splits into the number and the words under it. */
function FigureTile({ field, label, value, tone }: { field: string; label: string; value: string; tone?: 'ok' | 'warn' | 'danger' | undefined }) {
  const split = /^(\S+) \((.+)\)$/.exec(value);
  const main = split?.[1] ?? value;
  return <StatTile field={field} label={label} tone={tone} value={main.length > 8 ? <span className="stat-tile-text">{main}</span> : main} sub={split?.[2]} />;
}

/** The dashboard (SPEC-07 U8, scenario 12): every figure names the server field it comes from. */
export function OverviewPage() {
  const query = useQuery(TOOL, { action: 'overview' }, { refreshMs: 10_000 });
  return (
    <Frame title="Overview" about="What runs now, what waits or is blocked, and whether runs can execute here. The figures come from the environment as it answered last.">
      <QueryView query={query} what="the overview" empty="" lines={6}>
        {(value) => {
          const view = overviewFacts(value);
          const health = healthRows(value);
          const blocked = view.readiness.filter((item) => !item.ok);
          return (
            <>
              <PageCard title="Can runs execute?" body
                description={blocked.length === 0 ? 'Yes: the module is on, the orchestration service runs, a vendor runtime is found and the kill switch is off.' : `Not now: ${blocked.map((item) => item.label.toLowerCase()).join(', ')} ${blocked.length === 1 ? 'needs' : 'need'} attention.`}
                actions={<KillSwitch on={view.killSwitch} />}>
                <StatTiles label="Readiness">
                  {/* fixed-list: the readiness checks, a fixed set */}
                  {view.readiness.map((item) => (
                    <StatTile key={item.field} field={item.field} label={item.label} tone={item.ok ? 'ok' : 'warn'}
                      icon={item.ok ? 'pass' : 'warning'} value={<span className="stat-tile-text">{item.detail}</span>} />
                  ))}
                </StatTiles>
              </PageCard>
              <PageCard title="Runs" body description={view.window ?? 'The environment did not say how many runs these figures count.'}>
                <div className="stat-tiles stat-tiles--figures" role="group" aria-label="Run figures">
                  {view.facts.map((fact) => (
                    <FigureTile key={fact.field} field={fact.field} label={fact.label} value={fact.value} tone={fact.tone} />
                  ))}
                </div>
              </PageCard>
              <div className="orch-overview-grid">
                {health && (
                  <PageCard title="Health" body description="The service lease and its heartbeats, the runtimes, the database and the queue, each from the server's own evidence.">
                    <dl className="kv-list orch-health" data-testid="orch-health">
                      {/* fixed-list: the parts of the health model, a fixed set */}
                      {health.map((row) => (
                        <div key={row.field} data-field={row.field}>
                          <dt><Codicon name={row.ok ? 'pass' : 'warning'} className={row.ok ? 'kv-ok' : 'kv-warn'} /> {row.label}</dt>
                          <dd>{row.value}</dd>
                        </div>
                      ))}
                    </dl>
                  </PageCard>
                )}
                <NextRuns />
              </div>
            </>
          );
        }}
      </QueryView>
    </Frame>
  );
}

/**
 * SPEC-07 U8: what a schedule's status is, from the overview: active only
 * with the kill switch off and a host. The module is on, or the page would not show.
 */
export function useTruthfulSchedules() {
  const overview = useQuery(TOOL, { action: 'overview' }, { refreshMs: 15_000 });
  const ctx = scheduleContextOf(overview.result && !overview.result.isError ? overview.result.structuredContent : null);
  // SPEC-09 U7: a schedule that would fire but whose last fire was refused, or whose next fire the
  // server cannot work out (review 09-13), says why; one the server plans no fire time for is finished
  // (review 09-12). The designer's "Started by" says the same (review 10-R8 F2).
  return (rows: readonly Row[]): Row[] => rows.map((row) => ({
    ...row, enabled: row.status ?? null,
    status: truthfulScheduleStatus(row, ctx).status,
  }));
}

// SPEC-11 U6: the Runs page filters on the server; the table only sorts and pages what came.
const RUN_COLUMNS: readonly DataColumn<Row>[] = [
  { key: 'created', label: 'Started', render: time('created') },
  { key: 'agent', label: 'Agent' },
  { key: 'state', label: 'State', render: (row) => <State value={row.state} /> },
  { key: 'trigger', label: 'Trigger' },
  { key: 'vendor', label: 'Vendor' },
  { key: 'attempt', label: 'Attempt', numeric: true },
  { key: 'seconds', label: 'Seconds', numeric: true },
  { key: 'costUsd', label: 'Cost', numeric: true, render: (row) => cost(row.costUsd ?? null, row.costKind ?? null) },
  { key: 'error', label: 'Reason', wrap: true },
];

export function RunDetail({ id }: { id: string }) {
  const connection = useActiveConnection();
  const act = useAction();
  // `readAt`: when the last good read came (0: none yet). `stale`: why a later poll failed while that read stays.
  // `more`: the server has more log lines after `lastSeq` (SPEC-11 U6: the log comes a page at a time).
  type View = { id: string; state: string; detail: unknown; events: Record<string, unknown>[]; lines: LogLine[]; lastSeq: number; more: boolean; error: string | null; loaded: boolean; readAt: number; stale: { message: string; at: number } | null };
  const fresh = (run: string): View => ({ id: run, state: '', detail: null, events: [], lines: [], lastSeq: 0, more: false, error: null, loaded: false, readAt: 0, stale: null });
  const [view, setView] = useState<View>(() => fresh(id));
  const [attempt, setAttempt] = useState(0);
  // Another run in the same place starts from nothing: no lines, state or seq of the run before it.
  if (view.id !== id) setView(fresh(id));
  // SPEC-07 U10: one call at a time, only the lines after the last seq, and none once the run has finished.
  useEffect(() => {
    if (view.error !== null) return undefined;
    const call = nextRunCall(id, view.state, view.lastSeq, view.more);
    if (call === null) return undefined;
    let live = true;
    // A poll that fails after a good read keeps the state, events and lines read so far, says why, and
    // polls on (as QueryView's keepLastRead, review 10-R10 A1); a first read that fails shows the error.
    const failed = (message: string) => setView((old) => {
      if (old.id !== id) return old;
      return old.readAt > 0 ? { ...old, stale: { message, at: old.readAt } } : { ...old, error: message, loaded: true };
    });
    const timer = setTimeout(() => {
      void callTool(connection.id, TOOL, call).then((result) => {
        if (!live) return;
        if (result.isError) {
          failed(result.text || 'The environment refused the call');
          return;
        }
        const data = (result.structuredContent ?? {}) as { run?: { state?: unknown }; events?: unknown; logs?: unknown; logsMore?: unknown };
        const incoming = Array.isArray(data.logs) ? (data.logs as Record<string, unknown>[]).map((line) => ({ seq: Number(line.seq), text: String(line.text ?? '') })) : [];
        setView((old) => {
          if (old.id !== id) return old;
          const merged = mergeLogs(old.lines, incoming);
          return {
            id: old.id,
            state: typeof data.run?.state === 'string' ? data.run.state : old.state,
            detail: data,
            events: Array.isArray(data.events) ? (data.events as Record<string, unknown>[]) : old.events,
            lines: merged.lines, lastSeq: merged.lastSeq, more: data.logsMore === true,
            error: null, loaded: true, readAt: Date.now(), stale: null,
          };
        });
      }, (e: unknown) => {
        if (live) failed(e instanceof Error ? e.message : 'The environment could not be reached');
      });
    }, !view.loaded || view.more ? 0 : 3_000);
    return () => { live = false; clearTimeout(timer); };
  }, [id, view, attempt, connection.id]);
  const facts = runDetailFacts(view.detail);
  const snapshot = (view.detail as { snapshot?: unknown } | null)?.snapshot ?? null;
  return (
    <section aria-label={`Run ${short(id)}`} className="orch-run">
      {view.error !== null ? (
        <ErrorState title="This run could not be read" message={view.error}
          onRetry={async () => { setView((old) => ({ ...old, error: null })); setAttempt((n) => n + 1); }} />
      ) : !view.loaded ? <Skeleton lines={4} /> : (
        <>
          {view.stale && <p className="orch-degraded" role="alert" data-field="stale-read">{staleNote('the run', view.stale.message, new Date(view.stale.at).toLocaleTimeString(UI_LOCALE))}</p>}
          <div className="orch-run-head">
            <span data-field="run.state"><span className="sr-only">State: </span><State value={view.state} /></span>
            {replayable(view.state, snapshot) && (
              <Act label="Replay" of={`run ${short(id)}`} run={() => act({ action: 'runReplay', id })}
                confirm={{ title: `Replay run ${short(id)}?`, message: 'A new run starts with the context this run had, without push or deployment permission. A model may still answer differently.', confirmLabel: 'Replay' }} />
            )}
          </div>
          <dl className="kv-list" aria-label="Run details">
            {facts.map((fact) => (
              <div key={fact.field} data-field={fact.field}><dt>{fact.label}</dt><dd>{fact.value}</dd></div>
            ))}
          </dl>
          <h3 className="orch-section-title">Timeline</h3>
          <VirtualItems items={view.events} what="events">{(shown) => (<ol className="orch-timeline" aria-label="State changes">
            {shown.map((event) => (
              <li key={String(event.seq)}>
                <span className="orch-timeline-time">{when(typeof event.at === 'number' ? event.at : null)}</span>
                <span className="orch-timeline-what">{String(event.to).replace(/_/g, ' ')}{event.message ? <span className="hint">{String(event.message)}</span> : null}</span>
              </li>
            ))}
          </ol>)}</VirtualItems>
          <h3 className="orch-section-title">Output</h3>
          <Code className="orch-log" aria-label="Output" text={view.lines.length === 0 ? 'No output.' : view.lines.map((line) => line.text).join('\n')} />
        </>
      )}
    </section>
  );
}

const RUN_LIMIT = 100;

/** The server filters of the Runs page (SPEC-11 U6): applied with Apply, cleared with Clear. */
function RunsFilters({ value, onApply }: { value: RunsFilter; onApply: (filter: RunsFilter) => void }) {
  const [draft, setDraft] = useState<RunsFilter>(value);
  useEffect(() => setDraft(value), [value]);
  const problem = runsFilterProblem(draft);
  const field = (key: keyof RunsFilter, label: string, type = 'text', wide = false) => (
    <label className={`orch-filter-field${wide ? ' orch-filter-field--wide' : ''}`}>
      <span>{label}</span>
      <input className="settings-input" type={type} value={draft[key]} onChange={(event) => { const next = event.target.value; setDraft((old) => ({ ...old, [key]: next })); }} />
    </label>
  );
  return (
    <form className="orch-filters" aria-label="Run filters" onSubmit={(event) => { event.preventDefault(); if (!problem) onApply(draft); }}>
      <label className="orch-filter-field">
        <span>State</span>
        <select className="settings-input" value={draft.state} onChange={(event) => { const next = event.target.value; setDraft((old) => ({ ...old, state: next })); }}>
          <option value="">any</option>
          {RUN_STATES.map((state) => <option key={state} value={state}>{state.replace(/_/g, ' ')}</option>)}
        </select>
      </label>
      {field('trigger', 'Trigger')}
      {field('agent', 'Agent')}
      {field('vendor', 'Vendor')}
      {field('from', 'From (UTC date)', 'date')}
      {field('to', 'To (UTC date)', 'date')}
      {field('query', 'Search id, agent or reason', 'search', true)}
      <span className="orch-filter-buttons">
        <button type="button" className="btn btn-subtle" onClick={() => { setDraft(NO_RUNS_FILTER); onApply(NO_RUNS_FILTER); }}>Clear filters</button>
        <button type="submit" className="btn btn-secondary" disabled={problem !== null}><Codicon name="filter" /> Apply filters</button>
      </span>
      {problem && <p className="orch-degraded" role="alert">{problem}</p>}
    </form>
  );
}

/**
 * Every run that matches `args`, as one virtual list: the first page comes from `query` (read again
 * every few seconds), the rest a window at a time (offset and limit). The list is pinned to the
 * newest run of the first page, so runs that start later do not move the rows in view.
 */
export function useRunsSource(base: Record<string, unknown>) {
  const connection = useActiveConnection();
  // An environment from before windows refuses `offset`: it then gets the first page alone, as before.
  const [legacy, setLegacy] = useState(false);
  const args = legacy ? base : { ...base, offset: 0 };
  const query = useQuery(TOOL, args, { refreshMs: 5_000 });
  const refused = query.result?.isError === true && /\boffset\b/.test(query.result.text);
  useEffect(() => { if (refused) setLegacy(true); }, [refused]);
  const first = runsPageOf(query.result && !query.result.isError ? query.result.structuredContent : null);
  const newest = first.rows.reduce((top, row) => Math.max(top, Number(row.created ?? 0)), 0);
  const userTo = typeof base.to === 'number' ? base.to : null;
  const headTo = newest > 0 ? (userTo === null ? newest + 1 : Math.min(userTo, newest + 1)) : userTo;
  const list = JSON.stringify(base);
  // Runs that start later wait above the list until its top is in view, so the rows and the
  // scrollbar never move while it is scrolled.
  const atTop = useRef<() => boolean>(() => true);
  const held = useHeldPin(list, query.result ? headTo : null, () => atTop.current(), query.result);
  const pinTo = held.pin ?? headTo;
  const key = `${list}|${pinTo ?? ''}`;
  const seed = useMemo(() => (first.total !== null && pinTo === headTo ? { key, rows: first.rows, total: first.total } : null),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [query.result, key, headTo]);
  const source = useRangeSource<Row>({
    key,
    resetKey: list,
    pageSize: RUN_LIMIT,
    seed,
    enabled: first.total !== null,
    load: async (offset, limit) => {
      const result = await callTool(connection.id, TOOL, { ...base, limit, offset, ...(pinTo !== null ? { to: pinTo } : {}) });
      if (result.isError) throw new Error(result.text || 'The environment refused the call');
      const page = runsPageOf(result.structuredContent);
      return { rows: page.rows, total: page.total ?? offset + page.rows.length };
    },
  });
  atTop.current = source.atTop;
  return { query, source };
}

/** Whether a first page of runs carries a total, so the table can read the rest a window at a time. */
export const windowed = (data: unknown) => runsPageOf(data).total !== null;
export function RunsPage() {
  // SPEC-09 U5: the address can name a run to open, or an event or correlation to filter by.
  const nav = useNavigation();
  const filter = runsFilterOf(nav.item);
  const [server, setServer] = useState<RunsFilter>(NO_RUNS_FILTER);
  const { query, source } = useRunsSource({ action: 'runs', limit: RUN_LIMIT, ...filter.args, ...runsQueryArgs(server) });
  const filtered = filter.label !== null || Object.keys(runsQueryArgs(server)).length > 0;
  const degraded = useHostDegraded();
  const act = useAction();
  const [cancelling, setCancelling] = useState<{ rows: Row[]; clear: () => void } | null>(null);
  const once = useOnce();
  const cancelAll = (rows: Row[], clear: () => void) => once.run(async () => {
    for (const row of rows) await act({ action: 'runCancel', id: row.id });
    clear();
    setCancelling(null);
  });
  const bulk = (picked: Row[], clear: () => void): BulkAction[] => {
    const active = picked.filter((row) => CANCELLABLE_RUN_STATES.includes(String(row.state)));
    return [{
      id: 'cancel', label: 'Cancel', icon: 'circle-slash', danger: true,
      blocked: active.length === 0 ? 'None of the selected runs is active' : undefined,
      onRun: () => setCancelling({ rows: active, clear }),
    }];
  };
  return (
    <Frame title="Runs" about="Every run of every agent, newest first, filtered by the server. A cost that the runtime did not report is shown as unknown.">
      <PageCard title={filter.label ?? 'Runs'} body actions={filter.label ? <button type="button" className="btn btn-subtle btn-sm" onClick={() => nav.setItem(null)}>Show all runs</button> : undefined}>
        <RunsFilters value={server} onApply={setServer} />
        <Listing query={query} what="the runs" degraded={degraded} rows={runRows} keepLastRead
          empty={filtered
            ? <EmptyState variant="nomatch" title="Nothing matches" compact action={<button type="button" className="btn btn-secondary btn-sm" onClick={() => { setServer(NO_RUNS_FILTER); if (filter.label) nav.setItem(null); }}>Show all runs</button>}>No runs match these filters.</EmptyState>
            : <EmptyState icon="play" title="No runs yet" action={<a className="btn btn-sm" href="#/shared/agents">Run an agent</a>}>A run is recorded here when an agent runs by hand, on a schedule or in a workflow.</EmptyState>}>
          {(data) => (
            <>
              <DataTable label="Runs" what="runs" rows={runRows(data)} columns={RUN_COLUMNS} initialSort="created" initialDescending
                rowName={(row) => `run ${short(row.id)} of ${String(row.agent)}`} bulk={bulk}
                {...(windowed(data) ? { source } : {})}
                detail={(row) => <RunDetail id={row.id} />}
                actions={(row) => (
                  <>
                    {row.state === 'waiting_for_approval' && <Act label="Approve" of={`run ${short(row.id)}`} run={() => act({ action: 'runApprove', id: row.id })}
                      confirm={{ title: `Approve the run of ${String(row.agent)}?`, message: 'The run starts with the permissions and budget of its agent.', confirmLabel: 'Approve' }} />}
                    {CANCELLABLE_RUN_STATES.includes(String(row.state)) && <Act label="Cancel" danger of={`run ${short(row.id)}`} run={() => act({ action: 'runCancel', id: row.id })}
                      confirm={{ title: `Cancel the run of ${String(row.agent)}?`, message: 'A running run is stopped; what it already did stays.', confirmLabel: 'Cancel the run' }} />}
                    {['failed', 'timed_out', 'interrupted'].includes(String(row.state)) && <Act label="Retry" of={`run ${short(row.id)}`} run={() => act({ action: 'runRetry', id: row.id })} />}
                  </>
                )} />
            </>
          )}
        </Listing>
      </PageCard>
      {/* Only while this page shows: a dialog is portaled over the whole app. */}
      {filter.run && nav.active && (
        <Dialog title={`Run ${short(filter.run)}`} variant="drawer" onClose={() => nav.setItem(null)}>
          <div className="drawer-view"><RunDetail id={filter.run} /></div>
        </Dialog>
      )}
      {cancelling && (
        <ConfirmDialog title={`Cancel ${cancelling.rows.length} run${cancelling.rows.length === 1 ? '' : 's'}?`}
          message="Each active run is stopped; what it already did stays. A run the environment refuses to cancel is named."
          confirmLabel="Cancel the runs" busy={once.busy}
          onConfirm={() => void cancelAll(cancelling.rows, cancelling.clear)} onCancel={() => setCancelling(null)} />
      )}
    </Frame>
  );
}

const WORKFLOW_COLUMNS: readonly DataColumn<Row>[] = [
  { key: 'id', label: 'Workflow', search: true },
  { key: 'name', label: 'Name', search: true },
  { key: 'nodes', label: 'Nodes', numeric: true },
  { key: 'version', label: 'Version', render: (row) => <Badge icon="versions" label={`v${row.version ?? '?'}`} tone="muted" /> },
];

const WORKFLOW_RUN_COLUMNS: readonly DataColumn<Row>[] = [
  { key: 'created', label: 'Started', render: time('created') },
  { key: 'workflow', label: 'Workflow', filter: true, search: true },
  { key: 'state', label: 'State', filter: true, render: (row) => <State value={row.state} /> },
  { key: 'progress', label: 'Nodes' },
  { key: 'waiting', label: 'Waiting for approval' },
];

/** A workflow open in the designer; `seq` opens it afresh, also the same one again. */
type OpenWorkflow = { source: string | null; version: number | null; unknownKeys: readonly Problem[]; seq: number };

export function WorkflowsPage() {
  // Review 10-R8 F3: the address can name a workflow run to open (`run:<id>`, read by its id, also one
  // older than the newest 30) or a workflow to open in the designer (`workflow:<id>`).
  const nav = useNavigation();
  const item = workflowsItemOf(nav.item);
  const flows = useQuery(TOOL, { action: 'workflows' });
  const runs = useQuery(TOOL, { action: 'workflowRuns', limit: 30 }, { refreshMs: 5_000 });
  const degraded = useHostDegraded();
  const act = useAction();
  const [editing, setEditing] = useState<OpenWorkflow | null>(null);
  const connection = useActiveConnection();
  const toast = useToast();
  // An unsaved canvas is not dropped without a question (review 10-R2 A2): Close, Edit and New ask first.
  const dirty = useRef(false);
  const onDirty = useCallback((next: boolean) => { dirty.current = next; }, []);
  // While a save is on its way the designer is locked, and Close, Edit and New wait for it: it is
  // not discarded, and its answer closes only the editor that started it (review 10-R4 A1, A2).
  const [saving, setSaving] = useState(false);
  const savingNow = useRef(false);
  savingNow.current = saving;
  const shownSeq = useRef<number | null>(null);
  shownSeq.current = editing?.seq ?? null;
  const [discarding, setDiscarding] = useState<{ next: OpenWorkflow | null } | null>(null);
  const opened = useRef(0);
  const open = (next: Omit<OpenWorkflow, 'seq'> | null) => {
    if (savingNow.current) { toast('err', SAVE_WAIT); return; }
    const shown = next && { ...next, seq: ++opened.current };
    if (dirty.current) setDiscarding({ next: shown }); else setEditing(shown);
  };
  // Edit reads first, so two clicks can cross: only the answer of the last Edit or New clicked opens,
  // and a close (Close, Discard, the close after a save) drops an answer still on its way (review 10-R3 A1).
  const asked = useRef(0);
  const dropPending = () => { asked.current += 1; };
  // A stored workflow opens as workflowShow reads it, with the keys ax does not know (SPEC-10 U4): the list leaves them out unsaid.
  const edit = async (id: string) => {
    const mine = ++asked.current;
    try {
      const result = await callTool(connection.id, TOOL, { action: 'workflowShow', id });
      if (mine !== asked.current) return;
      const shown = result.isError ? null : shownWorkflow(result.structuredContent);
      if (!shown) { toast('err', result.text || `${id} could not be read`); return; }
      open({ source: JSON.stringify(shown.doc, null, 2), version: shown.version, unknownKeys: shown.unknownKeys });
    } catch (e) {
      if (mine !== asked.current) return;
      toast('err', e instanceof Error ? e.message : `${id} could not be read`);
    }
  };
  const openNew = () => { dropPending(); open({ source: null, version: null, unknownKeys: [] }); };
  // A workflow named in the address opens once in the designer, as Edit opens it (a failed read says
  // so); the address then drops it, without a history step, so the same link opens it again.
  const latest = useRef({ edit, clear: () => nav.replaceItem(null) });
  latest.current = { edit, clear: () => nav.replaceItem(null) };
  useEffect(() => {
    if (!nav.active || !item.workflow) return;
    void latest.current.edit(item.workflow);
    latest.current.clear();
  }, [nav.active, item.workflow]);
  // The close after a save is for the editor that saved; another one opened since stays.
  const closeAfterSave = (seq: number) => {
    if (shownSeq.current !== seq) return;
    dropPending();
    setEditing(null);
  };
  const editingId = editing?.source ? String((JSON.parse(editing.source) as { id?: unknown }).id ?? '') : null;
  // When the editor closes (Close, a save, Discard), the focus it had goes to that workflow's Edit, or to
  // New workflow, never to <body> (review 10-R23 A5).
  const closedId = useRef<string | null | undefined>(undefined);
  useEffect(() => {
    if (editing) { closedId.current = editingId; return; }
    if (closedId.current === undefined) return;
    const id = closedId.current;
    closedId.current = undefined;
    const active = document.activeElement;
    if (active !== null && active !== document.body) return;
    // Kept-alive pages stay in the document while hidden, and the Schedules page names a schedule's Edit the
    // same way, so only a button outside a hidden page counts (review 10-R24 A1).
    const shown = (selector: string) => Array.from(document.querySelectorAll<HTMLButtonElement>(selector))
      .filter((b) => b.closest('[hidden]') === null);
    const target = (id ? shown(`button[aria-label="Edit ${CSS.escape(id)}"]`)[0] : undefined)
      ?? shown('.card-actions button').find((b) => b.textContent === 'New workflow') ?? null;
    if (!target) return;
    target.focus({ preventScroll: true });
    if (document.activeElement !== target) returnWhenEnabled(target, null);
  }, [editing, editingId]);
  const [starting, setStarting] = useState<string | null>(null);
  const runTable = (data: unknown): Row[] => workflowRunRows(data).map((run) => ({
    id: run.id, workflow: run.workflow, state: run.state, created: run.created,
    progress: `${run.nodes.filter((node) => node.state === 'completed').length} of ${run.nodes.length} done`,
    waiting: run.nodes.filter((node) => node.state === 'waiting_for_approval').map((node) => node.node).join(', ') || null,
  }));
  return (
    <Frame title="Workflows" about="Several agents in a graph that ax checks before it stores it. Design it on a canvas, or edit its JSON or YAML source.">
      <PageCard title="Workflows" body actions={<button type="button" className="btn btn-sm" disabled={saving} onClick={openNew}><Codicon name="add" /> New workflow</button>}>
        <Listing query={flows} what="the workflows" degraded={degraded} rows={workflowRows}
          empty={<EmptyState icon="type-hierarchy-sub" title="No workflows yet" action={<button type="button" className="btn btn-sm" disabled={saving} onClick={openNew}><Codicon name="add" /> Create the first workflow</button>}>A workflow runs several agents in a graph that ax checks before it stores it.</EmptyState>}>
          {(data) => (
            <DataTable label="Workflows" what="workflows" rows={workflowRows(data)} columns={WORKFLOW_COLUMNS} initialSort="id" rowName={(row) => row.id}
              actions={(row) => (
                <>
                  <Act label="Edit" of={row.id} run={() => edit(row.id)} disabled={saving} />
                  <button type="button" className="btn btn-subtle btn-sm" aria-label={`Start ${row.id}`} onClick={() => setStarting(row.id)}>Start</button>
                  <Act label="Delete" danger of={row.id} run={() => act({ action: 'workflowDelete', id: row.id })}
                    confirm={{ title: `Delete ${row.id}?`, message: 'The workflow and its versions are removed. It is refused while a run of it is active; its finished runs stay.', confirmLabel: 'Delete' }} />
                </>
              )} />
          )}
        </Listing>
      </PageCard>
      {editing && <WorkflowEditor key={editing.seq} source={editing.source} version={editing.version} unknownKeys={editing.unknownKeys}
        onClose={() => closeAfterSave(editing.seq)} onCancel={() => { dropPending(); open(null); }} onDirty={onDirty} onBusy={setSaving} />}
      {discarding && (
        <ConfirmDialog
          title="Discard the workflow changes?"
          message={`The changes to ${editingId || 'the new workflow'} are not saved. Discarding them ${discarding.next ? `opens ${discarding.next.source === null ? 'a new workflow' : 'the workflow you chose'}` : 'closes the designer'}; the stored workflows stay as they are.`}
          confirmLabel="Discard"
          cancelLabel="Keep editing"
          onCancel={() => setDiscarding(null)}
          onConfirm={() => { dropPending(); const next = discarding.next; setDiscarding(null); dirty.current = false; setEditing(next); }}
        />
      )}
      {starting && (
        <StartDialog title={`Start ${starting}`} label="Start" field="Input" hint="Given to the nodes as {{input}}. Empty is allowed."
          onStart={(input) => act({ action: 'workflowStart', id: starting, input })} onClose={() => setStarting(null)} />
      )}
      {/* Only while this page shows: a dialog is portaled over the whole app. */}
      {item.run && nav.active && (
        <Dialog title={`Workflow run ${short(item.run)}`} variant="drawer" onClose={() => nav.setItem(null)}>
          {/* Review 10-R9 A2: keyed by the run, so a question opened on one run never stays open on another. */}
          <div className="drawer-view"><WorkflowRunView key={item.run} id={item.run} /></div>
        </Dialog>
      )}
      <PageCard title="Workflow runs" body description="Open a run to see it on its graph: each node with its live state, read again while the run goes on. Cancel, Approve, Reject and Retry are on the run.">
        <Listing query={runs} what="the workflow runs" degraded={degraded} rows={workflowRunRows} keepLastRead
          empty={<EmptyState icon="play-circle" title="No workflow runs yet" compact>Start a workflow above; its run shows here on its graph.</EmptyState>}>
          {(data) => (
            <DataTable label="Workflow runs" what="workflow runs" rows={runTable(data)} columns={WORKFLOW_RUN_COLUMNS} initialSort="created" initialDescending limit={30}
              rowName={(row) => `${String(row.workflow)} run ${short(row.id)}`}
              detail={(row) => <WorkflowRunView key={row.id} id={row.id} />}
              actions={(row) => row.state === 'running' ? (
                <Act label="Cancel" danger of={`${String(row.workflow)} run ${short(row.id)}`} run={() => act({ action: 'workflowCancel', id: row.id })}
                  confirm={{ title: `Cancel this run of ${String(row.workflow)}?`, message: 'Its running nodes are stopped and no further node starts.', confirmLabel: 'Cancel the run' }} />
              ) : null} />
          )}
        </Listing>
      </PageCard>
    </Frame>
  );
}

const AUDIT_LIMIT = 200;

/** An icon for an audit action by its verb: start, save, delete, grant, setting. */
function auditIcon(action: string): string {
  if (/start|run\b|fire/.test(action)) return 'play';
  if (/delete|remove/.test(action)) return 'trash';
  if (/grant/.test(action)) return 'shield';
  if (/setting|budget/.test(action)) return 'settings-gear';
  if (/create|save/.test(action)) return 'save';
  if (/cancel|stop|kill/.test(action)) return 'debug-stop';
  return 'circle-small';
}

const AUDIT_COLUMNS: readonly DataColumn<Row>[] = [
  { key: 'at', label: 'At', render: time('at') },
  { key: 'actor', label: 'Who', filter: true, search: true },
  { key: 'action', label: 'Action', filter: true, search: true, render: (row) => <Badge icon={auditIcon(String(row.action))} label={String(row.action)} tone={/refus|fail|denied|kill/.test(String(row.action)) ? 'danger' : 'muted'} /> },
  { key: 'subject', label: 'Subject', search: true, render: (row) => <span className="mono">{String(row.subject ?? '')}</span> },
  { key: 'detail', label: 'Detail', search: true, wrap: true },
];

/** The audit trail (SPEC-07 U11): who changed, started or stopped what. */
export function AuditPage() {
  const query = useQuery(TOOL, { action: 'audit', limit: AUDIT_LIMIT }, { refreshMs: 15_000 });
  return (
    <Frame title="Audit trail" about="Every change, start, stop and refusal, newest first, with who did it. Details were redacted when they were written.">
      <PageCard title="Audit trail" body description={`The latest ${AUDIT_LIMIT} entries, newest first.`}>
        <Listing query={query} what="the audit trail" rows={auditRows}
          empty={<EmptyState icon="history" title="Nothing recorded yet">Each change, start, stop and refusal is written here with who did it.</EmptyState>}>
          {(data) => (
            <DataTable label="Audit trail" what="entries" rows={auditRows(data)} columns={AUDIT_COLUMNS} initialSort="at" initialDescending limit={AUDIT_LIMIT}
              rowName={(row) => `${String(row.action)} ${String(row.subject)}`} />
          )}
        </Listing>
      </PageCard>
    </Frame>
  );
}

const AMOUNT_FIELDS: readonly { key: 'maxRuns' | 'maxCostUsd' | 'perRunDefaultUsd'; label: string; hint: string }[] = [
  { key: 'maxRuns', label: 'Runs', hint: 'Runs started in the period.' },
  { key: 'maxCostUsd', label: 'Cost (USD)', hint: 'Reported cost of finished runs plus what running ones reserved, in the period.' },
  { key: 'perRunDefaultUsd', label: 'Per-run default (USD)', hint: 'Reserved for a run whose agent sets no cost cap. Without one, such a run under a cost limit cannot be approved.' },
];

const SCOPE_HINTS: Record<string, string> = {
  project: 'Every run of this project.',
  agent: 'The runs of one agent.',
  schedule: 'The runs one schedule starts.',
  workflow: 'The runs of every run of one workflow.',
  vendor: 'The runs on one vendor (runtime).',
  installation: 'Every run on this machine, set in its ~/.ax/config.json.',
};

const AGENT_COST_COLUMNS: readonly DataColumn<Row>[] = [
  { key: 'id', label: 'Agent', search: true },
  { key: 'cost', label: 'Cost, every attempt' },
];

const PERIOD_WORDS: Record<string, string> = { day: 'per UTC day', week: 'per ISO week', month: 'per calendar month' };

/** "Project", "Agent e2e-writer": who a limit binds, from its label before the colon. */
function limitWho(row: BudgetUsageRow): string {
  const head = row.limit.split(':')[0] ?? row.limit;
  return head.charAt(0).toUpperCase() + head.slice(1);
}

function KindBadge({ kind }: { kind: string }) {
  return <Badge icon={kind === 'hard' ? 'lock' : 'info'} label={kind} tone={kind === 'hard' ? 'ok' : 'warn'} />;
}

/** One limit as a tile: what it binds, used of its limit with a bar, what is left in the period, and its kind. */
function LimitTile({ row }: { row: BudgetUsageRow }) {
  const usd = row.unit === 'usd';
  const metric = usd ? 'Cost' : 'Runs';
  if (row.limitValue === null) {
    // The per-run cap of each agent: no amount of its own, checked after the run.
    return (
      <StatTile label={row.limit} value={<>Per agent</>} badge={<KindBadge kind={row.kind} />} field={`limit:${row.id}`}
        sub={<>Each agent's own cap, checked after the run<span className="sr-only"> ({row.limit})</span></>} title={row.used} />
    );
  }
  const used = row.usedValue === null ? <Unknown why="The server did not report it" /> : usd ? `$${row.usedValue.toFixed(2)}` : String(row.usedValue);
  const of = usd ? `$${row.limitValue.toFixed(2)}` : String(row.limitValue);
  const share = row.usedValue === null ? 0 : row.usedValue / row.limitValue;
  return (
    <StatTile label={`${limitWho(row)} · ${metric}`} title={row.limit} field={`limit:${row.id}`}
      value={<>{used} <small>of {of}</small></>}
      tone={share >= 1 ? 'danger' : share >= 0.8 ? 'warn' : undefined}
      meter={row.usedValue === null ? undefined : { used: row.usedValue, limit: row.limitValue }}
      badge={<KindBadge kind={row.kind} />}
      sub={<><span className="sr-only">{row.limit}: </span>{row.remaining} left {PERIOD_WORDS[row.period] ?? ''}{row.reservedUsd !== null && row.reservedUsd > 0 ? ` · $${row.reservedUsd.toFixed(2)} reserved` : ''}</>} />
  );
}

/** What the limits do, folded: most readers know it. */
function HowLimitsWork() {
  return (
    <HelpNote summary="How limits work">
      <dl>
        <dt>Hard</dt><dd>Checked before each run starts. Money is reserved for a running run until it reports its cost.</dd>
        <dt>Estimate</dt><dd>Checked after the run, against the cost the runtime reported. A run is not stopped when it passes it.</dd>
        <dt>Scope</dt><dd>A limit binds the project, one agent, schedule, workflow or vendor, or every run on this machine. Every limit that applies to a run binds it; the narrowest one that refuses a run is named.</dd>
        <dt>Period</dt><dd>Calendar periods in UTC: a day, an ISO week from Monday, or a calendar month.</dd>
        <dt>Who</dt><dd>Changing limits needs the operator role. An unknown cost is never shown as $0.00.</dd>
      </dl>
    </HelpNote>
  );
}

const amountText = (value: number | null, usd: boolean): string => (value === null ? '—' : usd ? '$' + value.toFixed(2) : String(value));

const LIMIT_FORM_ID = 'budget-limit-form';

/** The blade that adds a limit, or changes one (`editing`: its scope, target and period stay). */
function LimitEditor({ editing, onDone }: { editing: ScopedLimit | null; onDone: () => void }) {
  const act = useAction();
  const once = useOnce();
  const start = limitForm(editing);
  const [form, setForm] = useState<LimitForm>(() => start);
  const [asking, setAsking] = useState(false);
  const { body, problems } = limitBody(form);
  const set = (patch: Partial<LimitForm>) => setForm((old) => ({ ...old, ...patch }));
  const name = limitName({ scope: form.scope, target: form.target.trim() || null, period: form.period });
  const amounts = body === null ? '' : AMOUNT_FIELDS.map((field) => `${field.label}: ${body[field.key] ?? 'none'}`).join('; ');
  const dirty = JSON.stringify(form) !== JSON.stringify(start);
  const touched = AMOUNT_FIELDS.some((field) => form[field.key] !== '') || form.target !== '';
  return (
    <Blade title={editing ? `Change the limit ${limitName(editing)}` : 'Add a limit'}
      subtitle={editing ? 'The scope, target and period stay; change the amounts.' : 'How many runs, or how much money, may be spent per period.'}
      dirty={dirty} busy={once.busy} what={editing ? `the limit ${limitName(editing)}` : 'the new limit'} onClose={onDone} testId="budget-limit-blade"
      footer={(close) => (
        <div className="form-footer">
          <div className="form-footer-state">{body ? <span className="hint">{name}</span> : null}</div>
          <div className="form-footer-actions">
            <button type="button" className="btn btn-secondary" disabled={once.busy} onClick={close}>Cancel</button>
            <button type="submit" form={LIMIT_FORM_ID} className="btn" disabled={!body || once.busy}>{editing ? 'Save limit' : 'Add limit'}</button>
          </div>
        </div>
      )}>
      <form id={LIMIT_FORM_ID} className="orch-limit-form" data-field="budget-limit-editor" noValidate
        onSubmit={(event) => { event.preventDefault(); if (body) setAsking(true); }}>
        <FormSection title="What it binds">
          <FormGrid cols={2}>
            <FormField id="limit-scope" label="Scope" help={SCOPE_HINTS[form.scope] ?? ''}>
              <select id="limit-scope" className="stg-input" aria-label="Scope" value={form.scope} disabled={editing !== null}
                onChange={(event) => set({ scope: event.target.value, target: scopeNeedsTarget(event.target.value) ? form.target : '' })}>
                {LIMIT_SCOPES.map((scope) => <option key={scope} value={scope}>{scope}</option>)}
              </select>
            </FormField>
            <FormField id="limit-period" label="Period" help="Calendar periods in UTC.">
              <select id="limit-period" className="stg-input" aria-label="Period" value={form.period} disabled={editing !== null} onChange={(event) => set({ period: event.target.value })}>
                {LIMIT_PERIODS.map((period) => <option key={period} value={period}>{period === 'week' ? 'week (ISO, from Monday)' : period === 'month' ? 'month (calendar)' : 'day'}</option>)}
              </select>
            </FormField>
            {scopeNeedsTarget(form.scope) && (
              <FormField id="limit-target" label="Target" help={`The id of the ${form.scope}.`} wide>
                <input id="limit-target" className="stg-input stg-input--mono" aria-label="Target" value={form.target} disabled={editing !== null} placeholder={`${form.scope} id`}
                  onChange={(event) => set({ target: event.target.value })} />
              </FormField>
            )}
          </FormGrid>
        </FormSection>
        <FormSection title="Amounts" description="Leave an amount empty for no limit on it. At least one is needed.">
          <FormGrid cols={3}>
            {AMOUNT_FIELDS.map((field) => (
              <FormField key={field.key} id={`limit-${field.key}`} label={field.label} help={field.hint}>
                <input id={`limit-${field.key}`} className="stg-input" aria-label={field.label} inputMode="decimal" value={form[field.key]} placeholder="none"
                  onChange={(event) => set({ [field.key]: event.target.value })} />
              </FormField>
            ))}
          </FormGrid>
        </FormSection>
        {/* fixed-list: the problems of the form being filled in */}
        {problems.length > 0 && touched && <ul className="orch-problems" role="alert">{problems.map((problem) => <li key={problem}>{problem}</li>)}</ul>}
      </form>
      {asking && body && (
        <ConfirmDialog title={editing ? `Change the limit ${name}?` : `Add the limit ${name}?`} message={`${amounts}. A run that would exceed it is not started.`}
          confirmLabel={editing ? 'Save limit' : 'Add limit'} busy={once.busy}
          onConfirm={() => void once.run(async () => { const done = await act({ action: 'limitsSet', body }); setAsking(false); if (done) onDone(); })}
          onCancel={() => setAsking(false)} />
      )}
    </Blade>
  );
}

type LimitRow = { id: string; name: string; runs: string; cost: string; perRun: string; source: string };

/** The limits per scope and period (SPEC-11 U3): listed, changed and removed; added from the page head. */
function LimitsList({ value, onAdd, onEdit }: { value: unknown; onAdd: () => void; onEdit: (limit: ScopedLimit) => void }) {
  const act = useAction();
  const once = useOnce();
  const view = budgetView(value);
  const [removing, setRemoving] = useState<ScopedLimit | null>(null);
  const rows: LimitRow[] = view.limits.map((limit) => ({
    id: `${limit.scope}/${limit.target ?? ''}/${limit.period}`, name: limitName(limit), runs: amountText(limit.maxRuns, false),
    cost: amountText(limit.maxCostUsd, true), perRun: amountText(limit.perRunDefaultUsd, true), source: limit.source,
  }));
  const byId = new Map(view.limits.map((limit) => [`${limit.scope}/${limit.target ?? ''}/${limit.period}`, limit]));
  const dash = (text: string) => (text === '—' ? <Unknown why="No limit on this" /> : text);
  const columns: DataColumn<LimitRow>[] = [
    { key: 'name', label: 'Limit', search: true },
    { key: 'runs', label: 'Runs', numeric: true, render: (row) => dash(row.runs) },
    { key: 'cost', label: 'Cost', numeric: true, render: (row) => dash(row.cost) },
    { key: 'perRun', label: 'Per-run default', numeric: true, render: (row) => dash(row.perRun) },
    { key: 'source', label: 'Stored in', render: (row) => <span className="mono">{row.source}</span> },
  ];
  return (
    <div data-field="budget-limits" className="orch-limits-list">
      <DataTable label="Limits" what="limits" rows={rows} columns={columns} initialSort="name" rowName={(row) => row.name}
        empty={{ icon: 'credit-card', title: 'No limits yet', text: 'Runs are not limited per period. Add a limit for the project, an agent, a schedule, a workflow or a vendor.',
          action: <button type="button" className="btn btn-sm" onClick={onAdd}><Codicon name="add" /> Add your first limit</button> }}
        actions={(row) => {
          const limit = byId.get(row.id);
          if (!limit) return null;
          // A limit of before 11-B is moved into the settings by the next read; it is changed there.
          const stored = limit.source === 'ax.json' || limit.source === 'config.json';
          return stored ? (
            <>
              <button type="button" className="btn btn-subtle btn-sm" aria-label={`Change ${row.name}`} disabled={once.busy} onClick={() => onEdit(limit)}><Codicon name="edit" /> Change</button>
              <button type="button" className="btn btn-subtle--remove btn-sm" aria-label={`Remove ${row.name}`} disabled={once.busy} onClick={() => setRemoving(limit)}><Codicon name="trash" /> Remove</button>
            </>
          ) : <span className="hint">Moved into the settings on the next read</span>;
        }} />
      {view.errors.length > 0 && (
        <div className="admin-actions orch-limits-clear">
          {[...new Set(view.errors.map((error) => error.file))].map((file) => {
            const scope = file === 'config.json' ? 'installation' : 'project';
            return (
              <button key={file} type="button" className="btn btn-danger-subtle btn-sm" disabled={once.busy}
                onClick={() => void once.run(async () => { await act({ action: 'limitsSet', body: { scope, clear: true } }); })}>
                Clear the {scope} limits and what cannot be read in {file}
              </button>
            );
          })}
        </div>
      )}
      {removing && (
        <ConfirmDialog title={`Remove the limit ${limitName(removing)}?`} message="Runs are no longer checked against it." confirmLabel="Remove limit" busy={once.busy}
          onConfirm={() => void once.run(async () => { await act({ action: 'limitsSet', body: removeBody(removing) }); setRemoving(null); })}
          onCancel={() => setRemoving(null)} />
      )}
    </div>
  );
}

/** Limits that cannot be read: the file, the stored text and the error (SPEC-11 U2). */
function UnreadableLimits({ value }: { value: unknown }) {
  const view = budgetView(value);
  if (view.errors.length === 0) return null;
  return (
    <div className="orch-error" role="alert" data-field="budget-unreadable">
      <strong>Some limits cannot be read</strong>
      {view.errors.map((error) => (
        <p key={error.file + error.raw}>
          The limits in {error.file} cannot be read ({error.error}); stored value: <code>{error.raw}</code>.
        </p>
      ))}
      <p>Every run needs approval and none can be approved until they are saved again or removed under Limits.</p>
    </div>
  );
}

/** The limits per scope and period (SPEC-07 U11, SPEC-11 U3) with their use (SPEC-11 U4) and the cost per agent. */
export function BudgetsPage() {
  const query = useQuery(TOOL, { action: 'limits' });
  const [editing, setEditing] = useState<ScopedLimit | 'new' | null>(null);
  const nav = useNavigation();
  const ok = query.result && !query.result.isError;
  return (
    <Frame title="Budgets" about="How many runs, and how much money, may be spent per period: for the project, an agent, a schedule, a workflow, a vendor or this machine."
      actions={ok ? <button type="button" className="btn" onClick={() => setEditing('new')}><Codicon name="add" /> Add a limit</button> : undefined}>
      <QueryView query={query} what="the budgets" empty="" lines={4}>
        {(value) => {
          const view = budgetView(value);
          const agents = agentRows({ agents: view.agents });
          return (
            <>
              <UnreadableLimits value={value} />
              {view.usage.some((row) => row.limitValue !== null) && (
                <StatTiles label="Limit use">
                  {view.usage.map((row) => <LimitTile key={row.id} row={row} />)}
                </StatTiles>
              )}
              <HowLimitsWork />
              <PageCard title="Limits" description="Each limit with what it allows per period and where it is stored.">
                <LimitsList value={value} onAdd={() => setEditing('new')} onEdit={setEditing} />
              </PageCard>
              <PageCard title="Cost per agent" description="What each agent's runs cost, every attempt counted. A cost the runtime did not report is said as unknown.">
                <DataTable label="Cost per agent" what="agents" rows={agents} columns={AGENT_COST_COLUMNS} initialSort="id" rowName={(row) => row.id}
                  empty={{ icon: 'hubot', title: 'No agent has run yet', text: 'The cost of each agent shows here after its first run.' }} />
              </PageCard>
            </>
          );
        }}
      </QueryView>
      {editing !== null && nav.active && (
        <LimitEditor key={editing === 'new' ? 'new' : `${editing.scope}/${editing.target ?? ''}/${editing.period}`}
          editing={editing === 'new' ? null : editing} onDone={() => setEditing(null)} />
      )}
    </Frame>
  );
}

const WORKER_COLUMNS: readonly DataColumn<Row>[] = [
  { key: 'id', label: 'Worker', search: true },
  { key: 'system', label: 'System' },
  { key: 'orchestration', label: 'Orchestration', render: (row) => <Badge icon={row.orchestration === 'on' ? 'check' : 'circle-slash'} label={String(row.orchestration)} tone={row.orchestration === 'on' ? 'ok' : 'warn'} /> },
  { key: 'runtimes', label: 'Runtimes', wrap: true },
  { key: 'isolation', label: 'Isolation', wrap: true },
];

export function WorkersPage() {
  const query = useQuery(TOOL, { action: 'workers' }, { refreshMs: 10_000 });
  const workersOf = (value: unknown): Row[] => {
    const data = (value ?? null) as { workers?: unknown } | null;
    const workers = Array.isArray(data?.workers) ? (data.workers as Record<string, unknown>[]) : [];
    return workers.map((worker) => {
      const runtimes = Array.isArray(worker.runtimes) ? (worker.runtimes as Record<string, unknown>[]) : [];
      return {
        id: String(worker.id), system: `${String(worker.os)} ${String(worker.arch)}`,
        orchestration: worker.orchestrationEnabled === true ? 'on' : 'off',
        runtimes: runtimes.length === 0 ? 'none found' : runtimes.map((runtime) => `${String(runtime.vendor)} ${String(runtime.version ?? '')}`.trim()).join(', '),
        isolation: Array.isArray(worker.isolation) ? worker.isolation.join(', ') : '-',
      };
    });
  };
  return (
    <Frame title="Workers" about="What can execute runs. Today that is the orchestration service of this environment; remote workers are not available yet.">
      <QueryView query={query} what="the workers" lines={3} empty="">
        {(value) => {
          const isolation = ((value ?? null) as { isolation?: { text?: unknown } } | null)?.isolation;
          const host = workerHost(value);
          const rows = workersOf(value);
          const runtimes = rows.filter((row) => row.runtimes !== 'none found').length;
          return (
            <>
              <StatTiles label="Execution">
                <StatTile label="Host" icon="server-process" tone={host === 'running' ? 'ok' : 'warn'}
                  value={<span className="stat-tile-text" data-field="host"><span className="sr-only">Host: </span>{host}</span>}
                  sub={host === 'absent' ? 'Runs are recorded but not executed until the orchestration service runs.' : 'The orchestration service of this environment executes runs.'} />
                <StatTile label="Workers" icon="server" value={rows.length} sub={`${runtimes} with a vendor runtime`} />
                <StatTile label="Isolation" icon="shield" value={<span className="stat-tile-text" data-field="isolation"><span className="sr-only">Isolation: </span>{typeof isolation?.text === 'string' ? isolation.text : 'not reported'}</span>} />
              </StatTiles>
              <PageCard title="Workers" description="Each machine that can execute runs, with its system, runtimes and isolation.">
                <DataTable label="Workers" what="workers" rows={rows} columns={WORKER_COLUMNS} initialSort="id" rowName={(row) => row.id}
                  empty={{ icon: 'server', title: 'No worker reports in', text: 'Start the orchestration service (ax schedule serve) on this machine; it shows here once it holds the lease.' }} />
              </PageCard>
            </>
          );
        }}
      </QueryView>
    </Frame>
  );
}

/** Where a capability's state comes from: a documentation link, or the recorded run. */
function Source({ source }: { source: string | null }) {
  const link = sourceLink(source);
  if (!link) return null;
  return link.href
    ? <a className="hint" href={link.href} target="_blank" rel="noopener noreferrer">source: {link.label}</a>
    : <span className="hint">source: {link.label}</span>;
}

function Capability({ state }: { state: string }) {
  const known = CAPABILITY_STATES[state] ?? CAPABILITY_STATES.not_verified;
  return <Badge icon="circle-filled" label={known?.label ?? state} tone={known?.tone} />;
}

export function VendorsPage() {
  const query = useQuery(TOOL, { action: 'vendors' });
  return (
    <Frame title="Vendors" about="What ax can do with each vendor. A cell says supported only when there is a named source for it; everything else is not yet verified.">
      <Listing query={query} what="the vendor matrix" rows={(data) => vendorRows(data).vendors}
        empty={<EmptyState icon="plug" title="No vendor matrix">This environment sent no vendors. An older ax may not know them yet.</EmptyState>}>
          {(data) => {
            const { capabilities, vendors } = vendorRows(data);
            const supported = (vendor: (typeof vendors)[number]) => Object.values(vendor.capabilities).filter((state) => state === 'supported').length;
            const rows: Row[] = vendors.map((vendor) => ({
              id: vendor.id, name: vendor.name, configuration: vendor.configuration, runtime: vendor.runtime,
              adapter: vendor.adapter ? 'yes' : 'no', installed: vendor.installed ?? (vendor.adapter ? 'not found' : 'not probed'),
            }));
            const columns: readonly DataColumn<Row>[] = [
              { key: 'name', label: 'Vendor', search: true },
              { key: 'configuration', label: 'Agent files', filter: true, render: (row) => <Capability state={String(row.configuration)} /> },
              { key: 'runtime', label: 'Running agents', filter: true, render: (row) => <Capability state={String(row.runtime)} /> },
              { key: 'adapter', label: 'Adapter', filter: true },
              { key: 'installed', label: 'On this machine' },
            ];
            return (
              <>
              <StatTiles label="Vendor summary">
                <StatTile label="Vendors" icon="plug" value={vendors.length} sub="Known to this ax" />
                <StatTile label="With an adapter" icon="debug-start" value={vendors.filter((vendor) => vendor.adapter).length} sub="ax can run their agents" tone="ok" />
                <StatTile label="On this machine" icon="device-desktop" value={vendors.filter((vendor) => vendor.installed && vendor.installed !== 'not found' && vendor.installed !== 'not probed').length} sub="A runtime was found" />
                <StatTile label="Verified capabilities" icon="verified" value={vendors.reduce((sum, vendor) => sum + supported(vendor), 0)} sub="Supported with a named source" />
              </StatTiles>
              <PageCard title="Vendors" description="Open a vendor for each capability with its source.">
              <DataTable label="Vendors" what="vendors" rows={rows} columns={columns} initialSort="name" rowName={(row) => String(row.name)}
                detail={(row) => {
                  const vendor = vendors.find((entry) => entry.id === row.id);
                  if (!vendor) return null;
                  return (
                    <section aria-label={`Capabilities of ${vendor.name}`}>
                      {vendor.notes && <p className="hint">{vendor.notes}</p>}
                      <ul className="orch-caps">
                        {/* fixed-list: the capabilities of one runtime, a fixed set */}
                        {capabilities.map((capability) => (
                          <li key={capability}>
                            <span>{capabilityLabel(capability)}</span>
                            <span><Capability state={vendor.capabilities[capability] ?? 'not_verified'} /> <Source source={vendor.sources[capability] ?? null} /></span>
                          </li>
                        ))}
                      </ul>
                    </section>
                  );
                }} />
              </PageCard>
              </>
            );
          }}
      </Listing>
    </Frame>
  );
}
