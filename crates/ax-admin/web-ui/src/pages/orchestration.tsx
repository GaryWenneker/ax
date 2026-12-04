import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import type { BulkAction } from '../components/BulkBar';
import DataTable, { type DataColumn } from '../components/DataTable';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import Badge from '../components/Badge';
import { Frame } from '../components/cards';
import ConfirmDialog from '../components/ConfirmDialog';
import { ErrorState, QueryView } from '../components/QueryView';
import {
  agentRows, keptRead, CANCELLABLE_RUN_STATES, hostDegraded, CAPABILITY_STATES, capabilityLabel, cost, mergeLogs, nextRunCall, percent, runRows, scheduleRows,
  scheduleStatus, sourceLink, stateTone, vendorRows, when, workerHost, workflowRows, workflowRunRows, type Cell, type LogLine, type Row,
} from '../orchestrationModel';
import { auditRows, eventRows, limitsBody, limitsForm, overviewFacts, type LimitsForm } from '../orchestrationPagesModel';
import { useQuery, useStore, useToast } from '../store/hooks';
import { PageCard, PageEmpty, Skeleton } from '../ui/Layout';
import { useOnce } from '../useOnce';
import { failureOf, stateOf } from '../viewState';
import { ScheduleEditor, StartDialog, WorkflowEditor } from './orchestrationEditors';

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
export function Act({ label, of, run, confirm }: { label: string; of?: string | undefined; run: () => Promise<unknown>; confirm?: Confirm | undefined }) {
  const once = useOnce();
  const [asking, setAsking] = useState(false);
  const go = () => once.run(async () => { await run(); setAsking(false); });
  return (
    <>
      <button type="button" className="btn btn-subtle btn-sm" disabled={once.busy} aria-busy={once.busy}
        aria-label={of ? `${label} ${of}` : undefined}
        onClick={() => (confirm ? setAsking(true) : void go())}>
        {once.busy && !asking ? `${label}…` : label}
      </button>
      {confirm && asking && (
        <ConfirmDialog title={confirm.title} message={confirm.message} confirmLabel={confirm.confirmLabel}
          busy={once.busy} onConfirm={() => void go()} onCancel={() => setAsking(false)} />
      )}
    </>
  );
}

/** A list read: a refusal shows the server's text and Retry, never the empty text (SPEC-07 U1). */
function Listing({ query, what, empty, rows, degraded = null, children }: {
  query: ReturnType<typeof useQuery>;
  what: string;
  empty: string;
  rows: (data: unknown) => readonly unknown[];
  /** Why the rows are shown but not acted on (SPEC-07 U2), or null. */
  degraded?: string | null;
  children: (data: unknown) => ReactNode;
}) {
  // Shown with rows, with none and with a failed read alike: what is started here would not run.
  return (
    <>
      {/* The line follows the list's own answer: not beside the off panel, even before the overview refreshes. */}
      {degraded && stateOf(query, {}).state !== 'disabled' && <p className="orch-degraded" role="status">{degraded}</p>}
      <QueryView query={query} what={what} empty={empty} options={{ isEmpty: (data) => rows(data).length === 0 }}>{children}</QueryView>
    </>
  );
}

/** SPEC-07 U2: with no service holding the lease, runs are recorded but not executed. */
function useHostDegraded(): string | null {
  const overview = useQuery(TOOL, { action: 'overview' }, { refreshMs: 15_000 });
  return hostDegraded(overview.result && !overview.result.isError ? overview.result.structuredContent : null);
}


export const short = (id: string) => id.slice(0, 8);
export const time = (key: string) => (row: Row) => when(row[key] ?? null);

/** The kill switch: both ways ask first, and it runs once (SPEC-07 U3). */
function KillSwitch({ on }: { on: boolean }) {
  const act = useAction();
  return (
    <Act label={on ? 'Turn kill switch off' : 'Stop everything'}
      run={() => act({ action: 'killSwitch', state: on ? 'off' : 'on' })}
      confirm={on
        ? { title: 'Turn the kill switch off?', message: 'Queued and scheduled runs start again.', confirmLabel: 'Turn it off' }
        : { title: 'Stop everything?', message: 'The kill switch stops every running run and starts no new one until it is turned off.', confirmLabel: 'Stop everything' }} />
  );
}

/** The dashboard (SPEC-07 U8, scenario 12): every figure names the server field it comes from. */
export function OverviewPage() {
  const query = useQuery(TOOL, { action: 'overview' }, { refreshMs: 10_000 });
  return (
    <Frame title="Overview" about="What runs now, what waits or is blocked, and whether runs can execute here. The figures come from the environment as it answered last.">
      <QueryView query={query} what="the overview" empty="" lines={6}>
        {(value) => {
          const view = overviewFacts(value);
          return (
            <>
              <PageCard title="Can runs execute?" description="Runs execute only when the module is on, the orchestration service runs, a vendor runtime is found and the kill switch is off."
                actions={<KillSwitch on={view.killSwitch} />}>
                <ul className="orch-ready">
                  {view.readiness.map((item) => (
                    <li key={item.field} data-field={item.field}>
                      <Badge icon={item.ok ? 'check' : 'warning'} label={item.label} tone={item.ok ? 'ok' : 'warn'} />
                      <span>{item.detail}</span>
                    </li>
                  ))}
                </ul>
              </PageCard>
              <PageCard title="Runs" description={view.window ?? 'The environment did not say how many runs these figures count.'}>
                <dl className="orch-figures">
                  {view.facts.map((fact) => (
                    <div key={fact.field} data-field={fact.field} className={fact.tone ? `orch-figure orch-figure--${fact.tone}` : 'orch-figure'}>
                      <dt>{fact.label}</dt>
                      <dd>{fact.value}</dd>
                    </div>
                  ))}
                </dl>
              </PageCard>
              <PageCard title="Next scheduled runs">
                {view.upcoming.length === 0
                  ? <p className="hint">No enabled schedule has a fire time ahead.</p>
                  : <ol className="orch-times">{view.upcoming.slice(0, 10).map((entry) => <li key={`${entry.schedule}-${entry.at}`}><span className="mono">{entry.schedule}</span> {when(entry.at)}</li>)}</ol>}
              </PageCard>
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
  const data = (overview.result && !overview.result.isError ? overview.result.structuredContent : null) as { killSwitch?: unknown; readiness?: { service?: unknown } } | null;
  const service = data?.readiness?.service;
  const ctx = {
    module: true,
    killSwitch: typeof data?.killSwitch === 'boolean' ? data.killSwitch : null,
    host: service === 'running' || service === 'absent' ? service : null,
  } as const;
  return (rows: readonly Row[]): Row[] => rows.map((row) => ({ ...row, enabled: row.status ?? null, status: scheduleStatus(row.status === 'active', ctx) }));
}

const SCHEDULE_COLUMNS: readonly DataColumn<Row>[] = [
  { key: 'id', label: 'Schedule', search: true },
  { key: 'agent', label: 'Agent', filter: true, search: true },
  { key: 'trigger', label: 'Fires', search: true },
  { key: 'status', label: 'Status', filter: true, render: (row) => <State value={row.status} /> },
  { key: 'nextRun', label: 'Next run', render: time('nextRun') },
  { key: 'lastRun', label: 'Last run', render: time('lastRun') },
  { key: 'overlap', label: 'Overlap' },
  { key: 'missed', label: 'Missed' },
];

export function NextTimes({ id }: { id: string }) {
  const query = useQuery(TOOL, { action: 'scheduleNext', id });
  const timesOf = (data: unknown) => {
    const times = ((data ?? null) as { times?: unknown } | null)?.times;
    return Array.isArray(times) ? times : [];
  };
  return (
    <section aria-label={`Next fire times of ${id}`}>
      <h3>Next fire times</h3>
      <QueryView query={query} what="the fire times" lines={3} options={{ isEmpty: (data) => timesOf(data).length === 0 }}
        empty={<p className="hint">This schedule has no fire times of its own: it runs on an event, at startup or when triggered.</p>}>
        {(data) => <ol className="orch-times">{timesOf(data).map((at) => <li key={String(at)}>{when(typeof at === 'number' ? at : null)}</li>)}</ol>}
      </QueryView>
    </section>
  );
}

/** The row buttons of a schedule: pause or resume, run now, edit, and delete (which asks first). */
export function ScheduleActions({ row, onEdit }: { row: Row; onEdit: () => void }) {
  const act = useAction();
  const enabled = row.enabled === 'active';
  return (
    <>
      <Act label={enabled ? 'Pause' : 'Resume'} of={row.id} run={() => act({ action: enabled ? 'schedulePause' : 'scheduleResume', id: row.id })} />
      <Act label="Run now" of={row.id} run={() => act({ action: 'scheduleTrigger', id: row.id })} />
      <button type="button" className="btn btn-subtle btn-sm" aria-label={`Edit ${row.id}`} onClick={onEdit}>Edit</button>
      <Act label="Delete" of={row.id} run={() => act({ action: 'scheduleDelete', id: row.id })}
        confirm={{ title: `Delete ${row.id}?`, message: 'The schedule stops starting runs and is removed. Runs it started stay.', confirmLabel: 'Delete' }} />
    </>
  );
}

export function SchedulesPage() {
  const query = useQuery(TOOL, { action: 'schedules' }, { refreshMs: 15_000 });
  const degraded = useHostDegraded();
  const [creating, setCreating] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);
  const truthful = useTruthfulSchedules();
  const agents = useQuery(TOOL, creating ? { action: 'agents' } : null);
  // The last good agents read: a row action reads it again, and a refused or changed
  // answer must not replace an open draft (the editor stays mounted; a failure is said in it).
  const goodAgents = useRef<unknown>(null);
  if (!creating) goodAgents.current = null;
  else goodAgents.current = keptRead(goodAgents.current, agents.result);
  const names = agentRows((goodAgents.current ?? null) as Parameters<typeof agentRows>[0]).filter((row) => row.status !== 'archived').map((row) => row.id);
  return (
    <Frame title="Schedules" about="When agents run. A schedule is its own record; an agent can have several. New schedules are paused.">
      <PageCard title="Schedules" actions={<button type="button" className="btn btn-sm" onClick={() => setCreating(true)}>New schedule</button>}>
        <Listing query={query} what="the schedules" degraded={degraded} rows={scheduleRows} empty="No schedules yet. Create one with `ax schedule create`.">
          {(data) => (
            <DataTable label="Schedules" what="schedules" rows={truthful(scheduleRows(data))} columns={SCHEDULE_COLUMNS} initialSort="id" rowName={(row) => row.id}
              detail={(row) => <NextTimes id={row.id} />}
              actions={(row) => <ScheduleActions row={row} onEdit={() => { setEditing(row.id); setCreating(false); }} />} />
          )}
        </Listing>
      </PageCard>
      {creating && (goodAgents.current !== null
        ? <ScheduleEditor agents={names} agentsFailed={failureOf(agents)} onClose={() => setCreating(false)} />
        : failureOf(agents) ? <ErrorState title="The agents could not be read, so no schedule can be made" message={failureOf(agents)} onRetry={agents.refetch} />
        : <Skeleton lines={4} />)}
      {editing && <ScheduleEditor key={editing} agents={[]} editId={editing} onClose={() => setEditing(null)} />}
    </Frame>
  );
}

const RUN_COLUMNS: readonly DataColumn<Row>[] = [
  { key: 'created', label: 'Started', render: time('created') },
  { key: 'agent', label: 'Agent', filter: true, search: true },
  { key: 'state', label: 'State', filter: true, render: (row) => <State value={row.state} /> },
  { key: 'trigger', label: 'Trigger', filter: true },
  { key: 'vendor', label: 'Vendor', filter: true },
  { key: 'attempt', label: 'Attempt' },
  { key: 'seconds', label: 'Seconds' },
  { key: 'costUsd', label: 'Cost', render: (row) => cost(row.costUsd ?? null, row.costKind ?? null) },
  { key: 'error', label: 'Reason', search: true },
];

export function RunDetail({ id }: { id: string }) {
  const connection = useActiveConnection();
  type View = { id: string; state: string; events: Record<string, unknown>[]; lines: LogLine[]; lastSeq: number; error: string | null; loaded: boolean };
  const fresh = (run: string): View => ({ id: run, state: '', events: [], lines: [], lastSeq: 0, error: null, loaded: false });
  const [view, setView] = useState<View>(() => fresh(id));
  const [attempt, setAttempt] = useState(0);
  // Another run in the same place starts from nothing: no lines, state or seq of the run before it.
  if (view.id !== id) setView(fresh(id));
  // SPEC-07 U10: one call at a time, only the lines after the last seq, and none once the run has finished.
  useEffect(() => {
    if (view.error !== null) return undefined;
    const call = nextRunCall(id, view.state, view.lastSeq);
    if (call === null) return undefined;
    let live = true;
    const timer = setTimeout(() => {
      void callTool(connection.id, TOOL, call).then((result) => {
        if (!live) return;
        if (result.isError) {
          setView((old) => (old.id !== id ? old : { ...old, error: result.text || 'The environment refused the call', loaded: true }));
          return;
        }
        const data = (result.structuredContent ?? {}) as { run?: { state?: unknown }; events?: unknown; logs?: unknown };
        const incoming = Array.isArray(data.logs) ? (data.logs as Record<string, unknown>[]).map((line) => ({ seq: Number(line.seq), text: String(line.text ?? '') })) : [];
        setView((old) => {
          if (old.id !== id) return old;
          const merged = mergeLogs(old.lines, incoming);
          return {
            id: old.id,
            state: typeof data.run?.state === 'string' ? data.run.state : old.state,
            events: Array.isArray(data.events) ? (data.events as Record<string, unknown>[]) : old.events,
            lines: merged.lines, lastSeq: merged.lastSeq, error: null, loaded: true,
          };
        });
      }, (e: unknown) => {
        if (live) setView((old) => (old.id !== id ? old : { ...old, error: e instanceof Error ? e.message : 'The environment could not be reached', loaded: true }));
      });
    }, view.loaded ? 3_000 : 0);
    return () => { live = false; clearTimeout(timer); };
  }, [id, view, attempt, connection.id]);
  return (
    <section aria-label={`Run ${short(id)}`}>
      <p className="hint">State changes and output. The output follows the run until it has finished.</p>
      {view.error !== null ? (
        <ErrorState title="This run could not be read" message={view.error}
          onRetry={async () => { setView((old) => ({ ...old, error: null })); setAttempt((n) => n + 1); }} />
      ) : !view.loaded ? <Skeleton lines={4} /> : (
        <>
          <p className="hint" data-field="run.state">State: <State value={view.state} /></p>
          <ol className="orch-times">
            {view.events.map((event) => <li key={String(event.seq)}>{when(typeof event.at === 'number' ? event.at : null)}: {String(event.to).replace(/_/g, ' ')}{event.message ? ` (${String(event.message)})` : ''}</li>)}
          </ol>
          <pre className="orch-log" aria-label="Output">{view.lines.length === 0 ? 'No output.' : view.lines.map((line) => line.text).join('\n')}</pre>
        </>
      )}
    </section>
  );
}

const RUN_LIMIT = 100;

export function RunsPage() {
  const query = useQuery(TOOL, { action: 'runs', limit: RUN_LIMIT }, { refreshMs: 5_000 });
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
    <Frame title="Runs" about="Every run of every agent, newest first. A cost that the runtime did not report is shown as unknown.">
      <PageCard title="Runs">
        <Listing query={query} what="the runs" degraded={degraded} rows={runRows} empty="No runs yet.">
          {(data) => (
            <DataTable label="Runs" what="runs" rows={runRows(data)} columns={RUN_COLUMNS} initialSort="created" initialDescending limit={RUN_LIMIT}
              rowName={(row) => `run ${short(row.id)} of ${String(row.agent)}`} bulk={bulk}
              detail={(row) => <RunDetail id={row.id} />}
              actions={(row) => (
                <>
                  {row.state === 'waiting_for_approval' && <Act label="Approve" of={`run ${short(row.id)}`} run={() => act({ action: 'runApprove', id: row.id })}
                    confirm={{ title: `Approve the run of ${String(row.agent)}?`, message: 'The run starts with the permissions and budget of its agent.', confirmLabel: 'Approve' }} />}
                  {CANCELLABLE_RUN_STATES.includes(String(row.state)) && <Act label="Cancel" of={`run ${short(row.id)}`} run={() => act({ action: 'runCancel', id: row.id })}
                    confirm={{ title: `Cancel the run of ${String(row.agent)}?`, message: 'A running run is stopped; what it already did stays.', confirmLabel: 'Cancel the run' }} />}
                  {['failed', 'timed_out', 'interrupted'].includes(String(row.state)) && <Act label="Retry" of={`run ${short(row.id)}`} run={() => act({ action: 'runRetry', id: row.id })} />}
                </>
              )} />
          )}
        </Listing>
      </PageCard>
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
  { key: 'nodes', label: 'Nodes' },
  { key: 'version', label: 'Version', render: (row) => `v${row.version ?? '?'}` },
];

const WORKFLOW_RUN_COLUMNS: readonly DataColumn<Row>[] = [
  { key: 'created', label: 'Started', render: time('created') },
  { key: 'workflow', label: 'Workflow', filter: true, search: true },
  { key: 'state', label: 'State', filter: true, render: (row) => <State value={row.state} /> },
  { key: 'progress', label: 'Nodes' },
  { key: 'waiting', label: 'Waiting for approval' },
];

export function WorkflowsPage() {
  const flows = useQuery(TOOL, { action: 'workflows' });
  const runs = useQuery(TOOL, { action: 'workflowRuns', limit: 30 }, { refreshMs: 5_000 });
  const degraded = useHostDegraded();
  const act = useAction();
  const [editing, setEditing] = useState<{ source: string | null; version: number | null } | null>(null);
  const [starting, setStarting] = useState<string | null>(null);
  const stored = new Map<string, { source: string; version: number | null }>(
    (((flows.result?.structuredContent ?? null) as { workflows?: { workflow?: { id?: string }; version?: unknown }[] } | null)?.workflows ?? [])
      .map((entry) => [String(entry.workflow?.id ?? ''), { source: JSON.stringify(entry.workflow, null, 2), version: typeof entry.version === 'number' ? entry.version : null }]),
  );
  const runList = workflowRunRows(runs.result?.structuredContent ?? null);
  const runTable = (data: unknown): Row[] => workflowRunRows(data).map((run) => ({
    id: run.id, workflow: run.workflow, state: run.state, created: run.created,
    progress: `${run.nodes.filter((node) => node.state === 'completed').length} of ${run.nodes.length} done`,
    waiting: run.nodes.filter((node) => node.state === 'waiting_for_approval').map((node) => node.node).join(', ') || null,
  }));
  return (
    <Frame title="Workflows" about="Several agents in a graph that ax has checked for cycles. Edit the source and see the graph beside it.">
      <PageCard title="Workflows" actions={<button type="button" className="btn btn-sm" onClick={() => setEditing({ source: null, version: null })}>New workflow</button>}>
        <Listing query={flows} what="the workflows" degraded={degraded} rows={workflowRows} empty="No workflows yet. Create one with `ax workflow create`.">
          {(data) => (
            <DataTable label="Workflows" what="workflows" rows={workflowRows(data)} columns={WORKFLOW_COLUMNS} initialSort="id" rowName={(row) => row.id}
              actions={(row) => (
                <>
                  <Act label="Edit" of={row.id} run={async () => { const found = stored.get(row.id); setEditing(found ? { source: found.source, version: found.version } : null); }} />
                  <button type="button" className="btn btn-subtle btn-sm" aria-label={`Start ${row.id}`} onClick={() => setStarting(row.id)}>Start</button>
                  <Act label="Delete" of={row.id} run={() => act({ action: 'workflowDelete', id: row.id })}
                    confirm={{ title: `Delete ${row.id}?`, message: 'The workflow and its versions are removed. It is refused while a run of it is active; its finished runs stay.', confirmLabel: 'Delete' }} />
                </>
              )} />
          )}
        </Listing>
      </PageCard>
      {editing && <WorkflowEditor key={editing.source ?? 'new'} source={editing.source} version={editing.version} onClose={() => setEditing(null)} />}
      {starting && (
        <StartDialog title={`Start ${starting}`} label="Start" field="Input" hint="Given to the nodes as {{input}}. Empty is allowed."
          onStart={(input) => act({ action: 'workflowStart', id: starting, prompt: input })} onClose={() => setStarting(null)} />
      )}
      <PageCard title="Workflow runs" description="Open a run to see each node with its recorded state. An approval node waits for a person.">
        <Listing query={runs} what="the workflow runs" degraded={degraded} rows={workflowRunRows} empty="No workflow runs yet.">
          {(data) => (
            <DataTable label="Workflow runs" what="workflow runs" rows={runTable(data)} columns={WORKFLOW_RUN_COLUMNS} initialSort="created" initialDescending limit={30}
              rowName={(row) => `${String(row.workflow)} run ${short(row.id)}`}
              detail={(row) => {
                const run = runList.find((entry) => entry.id === row.id);
                return (
                  <ol className="orch-nodes" aria-label="Nodes">
                    {(run?.nodes ?? []).map((node) => (
                      <li key={node.node}>
                        <span className="mono">{node.node}</span> <State value={node.state} /> <span className="hint">{node.message}</span>
                        {node.state === 'waiting_for_approval' && <Act label="Approve" of={node.node} run={() => act({ action: 'workflowApprove', id: row.id, node: node.node })}
                          confirm={{ title: `Approve ${node.node}?`, message: 'The workflow goes on past this node.', confirmLabel: 'Approve' }} />}
                      </li>
                    ))}
                  </ol>
                );
              }}
              actions={(row) => row.state === 'running' ? (
                <Act label="Cancel" of={`${String(row.workflow)} run ${short(row.id)}`} run={() => act({ action: 'workflowCancel', id: row.id })}
                  confirm={{ title: `Cancel this run of ${String(row.workflow)}?`, message: 'Its running nodes are stopped and no further node starts.', confirmLabel: 'Cancel the run' }} />
              ) : null} />
          )}
        </Listing>
      </PageCard>
    </Frame>
  );
}

const EVENT_LIMIT = 200;

const EVENT_COLUMNS: readonly DataColumn<Row>[] = [
  { key: 'at', label: 'At', render: time('at') },
  { key: 'type', label: 'Type', filter: true, search: true },
  { key: 'source', label: 'Source', filter: true, search: true },
  { key: 'origin', label: 'From run', search: true },
  { key: 'depth', label: 'Depth' },
  { key: 'status', label: 'Status', filter: true, render: (row) => <Badge icon="circle-filled" label={String(row.status)} tone={row.status === 'processed' ? 'ok' : 'info'} /> },
  { key: 'payload', label: 'Payload', search: true, render: (row) => <span className="mono orch-clip">{String(row.payload ?? '') || '-'}</span> },
];

/** The event log (SPEC-07 U11): what can start schedules, newest first. */
export function EventsPage() {
  const query = useQuery(TOOL, { action: 'events', limit: EVENT_LIMIT }, { refreshMs: 10_000 });
  return (
    <Frame title="Events" about="Events that can start schedules: recorded with `ax event emit`, by a webhook or by a run. Waiting means no schedule has processed it yet.">
      <PageCard title="Events">
        <Listing query={query} what="the events" rows={eventRows} empty="No events yet. Record one with `ax event emit`.">
          {(data) => (
            <DataTable label="Events" what="events" rows={eventRows(data)} columns={EVENT_COLUMNS} initialSort="at" initialDescending limit={EVENT_LIMIT}
              rowName={(row) => `event ${String(row.type)} ${short(row.id)}`}
              detail={(row) => <pre className="orch-log" aria-label="Payload">{row.payload ? JSON.stringify(JSON.parse(String(row.payload)), null, 2) : 'No payload.'}</pre>} />
          )}
        </Listing>
      </PageCard>
    </Frame>
  );
}

const AUDIT_LIMIT = 200;

const AUDIT_COLUMNS: readonly DataColumn<Row>[] = [
  { key: 'at', label: 'At', render: time('at') },
  { key: 'actor', label: 'Who', filter: true, search: true },
  { key: 'action', label: 'Action', filter: true, search: true },
  { key: 'subject', label: 'Subject', search: true },
  { key: 'detail', label: 'Detail', search: true },
];

/** The audit trail (SPEC-07 U11): who changed, started or stopped what. */
export function AuditPage() {
  const query = useQuery(TOOL, { action: 'audit', limit: AUDIT_LIMIT }, { refreshMs: 15_000 });
  return (
    <Frame title="Audit trail" about="Every change, start, stop and refusal, newest first, with who did it. Details were redacted when they were written.">
      <PageCard title="Audit trail">
        <Listing query={query} what="the audit trail" rows={auditRows} empty="The audit trail is empty.">
          {(data) => (
            <DataTable label="Audit trail" what="entries" rows={auditRows(data)} columns={AUDIT_COLUMNS} initialSort="at" initialDescending limit={AUDIT_LIMIT}
              rowName={(row) => `${String(row.action)} ${String(row.subject)}`} />
          )}
        </Listing>
      </PageCard>
    </Frame>
  );
}

const LIMIT_FIELDS: readonly { key: keyof LimitsForm; label: string; hint: string }[] = [
  { key: 'maxRunsPerDay', label: 'Runs per day', hint: 'Runs started per UTC day.' },
  { key: 'maxCostPerDayUsd', label: 'Cost per day (USD)', hint: 'Reported cost of finished runs plus what running ones reserved, per UTC day.' },
  { key: 'maxCostPer30DaysUsd', label: 'Cost per 30 days (USD)', hint: 'The same over the last 30 days.' },
];

function LimitsEditor({ stored }: { stored: unknown }) {
  const act = useAction();
  const once = useOnce();
  const [form, setForm] = useState<LimitsForm>(() => limitsForm(stored));
  const [asking, setAsking] = useState(false);
  const { body, problems } = limitsBody(form);
  const changed = JSON.stringify(limitsForm(stored)) !== JSON.stringify(form);
  const summary = body === null ? '' : LIMIT_FIELDS.map((field) => `${field.label}: ${body[field.key] ?? 'no limit'}`).join('; ');
  return (
    <form className="orch-limits" onSubmit={(event) => { event.preventDefault(); if (body && changed) setAsking(true); }}>
      {LIMIT_FIELDS.map((field) => (
        <label key={field.key} className="admin-field">
          <span className="admin-field-label">{field.label}</span>
          <input className="settings-input" inputMode="decimal" value={form[field.key]} placeholder="no limit"
            onChange={(event) => setForm((old) => ({ ...old, [field.key]: event.target.value }))} />
          <span className="admin-field-hint">{field.hint}</span>
        </label>
      ))}
      {problems.length > 0 && <ul className="orch-problems" role="alert">{problems.map((problem) => <li key={problem}>{problem}</li>)}</ul>}
      <div className="admin-actions">
        <button type="submit" className="btn btn-sm" disabled={!body || !changed || once.busy}>Save limits</button>
        {changed && <button type="button" className="btn btn-subtle btn-sm" disabled={once.busy} onClick={() => setForm(limitsForm(stored))}>Undo changes</button>}
      </div>
      {asking && body && (
        <ConfirmDialog title="Change the period limits?" message={`${summary}. A run that would exceed a limit is not started.`}
          confirmLabel="Save limits" busy={once.busy}
          onConfirm={() => void once.run(async () => { await act({ action: 'limitsSet', body }); setAsking(false); })}
          onCancel={() => setAsking(false)} />
      )}
    </form>
  );
}

/** The period limits (SPEC-07 U11, C4). Budget scopes per agent or schedule come in phase 11. */
export function BudgetsPage() {
  const query = useQuery(TOOL, { action: 'limits' });
  return (
    <Frame title="Budgets" about="How many runs, and how much money, this project may spend per period. An empty field is no limit. Budgets per agent, schedule or workflow are not available yet.">
      <PageCard title="Period limits" description="Changing them needs the operator role. The environment checks them before each run starts.">
        <QueryView query={query} what="the period limits" empty="" lines={3}>
          {(value) => <LimitsEditor key={JSON.stringify(value)} stored={value} />}
        </QueryView>
      </PageCard>
    </Frame>
  );
}

const WORKER_COLUMNS: readonly DataColumn<Row>[] = [
  { key: 'id', label: 'Worker', search: true },
  { key: 'system', label: 'System' },
  { key: 'orchestration', label: 'Orchestration', render: (row) => <Badge icon={row.orchestration === 'on' ? 'check' : 'circle-slash'} label={String(row.orchestration)} tone={row.orchestration === 'on' ? 'ok' : 'warn'} /> },
  { key: 'runtimes', label: 'Runtimes' },
  { key: 'isolation', label: 'Isolation' },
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
      <PageCard title="Workers">
        <QueryView query={query} what="the workers" lines={3} empty="">
          {(value) => {
            const isolation = ((value ?? null) as { isolation?: { text?: unknown } } | null)?.isolation;
            const host = workerHost(value);
            const rows = workersOf(value);
            return (
              <>
                <p className="hint" data-field="host">Host: {host}{host === 'absent' ? '. Runs are recorded but not executed until the orchestration service runs.' : ''}</p>
                <p className="hint" data-field="isolation">{typeof isolation?.text === 'string' ? `Isolation: ${isolation.text}` : 'Isolation: not reported'}</p>
                {rows.length > 0 && <DataTable label="Workers" what="workers" rows={rows} columns={WORKER_COLUMNS} initialSort="id" rowName={(row) => row.id} />}
              </>
            );
          }}
        </QueryView>
      </PageCard>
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
      <PageCard title="Vendors">
        <Listing query={query} what="the vendor matrix" rows={(data) => vendorRows(data).vendors} empty="No vendor matrix.">
          {(data) => {
            const { capabilities, vendors } = vendorRows(data);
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
              <DataTable label="Vendors" what="vendors" rows={rows} columns={columns} initialSort="name" rowName={(row) => String(row.name)}
                detail={(row) => {
                  const vendor = vendors.find((entry) => entry.id === row.id);
                  if (!vendor) return null;
                  return (
                    <section aria-label={`Capabilities of ${vendor.name}`}>
                      {vendor.notes && <p className="hint">{vendor.notes}</p>}
                      <ul className="orch-caps">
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
            );
          }}
        </Listing>
      </PageCard>
    </Frame>
  );
}
