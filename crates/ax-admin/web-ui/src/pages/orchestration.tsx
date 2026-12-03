import { useCallback, useState, type ReactNode } from 'react';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import Badge from '../components/Badge';
import { Frame } from '../components/cards';
import ConfirmDialog from '../components/ConfirmDialog';
import { QueryView } from '../components/QueryView';
import {
  agentRows, CAPABILITY_STATES, capabilityLabel, cost, percent, runRows, scheduleRows, sortRows, stateTone,
  vendorRows, when, workflowRows, workflowRunRows, type Cell, type Row,
} from '../orchestrationModel';
import { useQuery, useStore, useToast } from '../store/hooks';
import { PageCard, PageEmpty, Skeleton } from '../ui/Layout';
import { useOnce } from '../useOnce';
import { AgentDetail, AgentEditor, ScheduleEditor, WorkflowEditor } from './orchestrationEditors';

const TOOL = 'ax_orchestration';

interface Column {
  key: string;
  label: string;
  render?: (value: Cell, row: Row) => ReactNode;
}

function State({ value }: { value: Cell }) {
  const state = typeof value === 'string' ? value : '';
  return <Badge icon="circle-filled" label={state.replace(/_/g, ' ') || '-'} tone={stateTone(state)} />;
}

/** A compact table; a click on a column head sorts by it, a second click reverses. */
function SortTable({ label, columns, rows, initial, actions }: {
  label: string;
  columns: readonly Column[];
  rows: readonly Row[];
  initial: string;
  actions?: (row: Row) => ReactNode;
}) {
  const [sort, setSort] = useState<{ column: string; descending: boolean }>({ column: initial, descending: false });
  const sorted = sortRows(rows, sort.column, sort.descending);
  return (
    <div className="orch-scroll">
      <table className="stg-table orch-table" aria-label={label}>
        <thead>
          <tr>
            {columns.map((column) => (
              <th key={column.key} scope="col" aria-sort={sort.column === column.key ? (sort.descending ? 'descending' : 'ascending') : 'none'}>
                <button type="button" className="orch-sort" onClick={() => setSort((old) => ({ column: column.key, descending: old.column === column.key ? !old.descending : false }))}>
                  {column.label}{sort.column === column.key ? (sort.descending ? ' ▾' : ' ▴') : ''}
                </button>
              </th>
            ))}
            {actions && <th scope="col"><span className="sr-only">Actions</span></th>}
          </tr>
        </thead>
        <tbody>
          {sorted.map((row) => (
            <tr key={String(row.id)}>
              {columns.map((column) => (
                <td key={column.key}>{column.render ? column.render(row[column.key] ?? null, row) : (row[column.key] ?? '-')}</td>
              ))}
              {actions && <td className="orch-actions">{actions(row)}</td>}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/**
 * Runs one changing action, says what happened, and reloads the lists.
 * Success is said only when the environment did not refuse (SPEC-07 U3).
 */
function useAction() {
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
function Act({ label, of, run, confirm }: { label: string; of?: string | undefined; run: () => Promise<unknown>; confirm?: Confirm | undefined }) {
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
function Listing({ query, what, empty, rows, children }: {
  query: ReturnType<typeof useQuery>;
  what: string;
  empty: string;
  rows: (data: unknown) => readonly unknown[];
  children: (data: unknown) => ReactNode;
}) {
  return <QueryView query={query} what={what} empty={empty} options={{ isEmpty: (data) => rows(data).length === 0 }}>{children}</QueryView>;
}

function Status() {
  const query = useQuery(TOOL, { action: 'overview' }, { refreshMs: 10_000 });
  const act = useAction();
  return (
    <QueryView query={query} what="the overview" empty="" lines={2}>
      {(value) => <StatusFacts data={(value ?? {}) as Record<string, unknown>} act={act} />}
    </QueryView>
  );
}

function StatusFacts({ data, act }: { data: Record<string, unknown>; act: ReturnType<typeof useAction> }) {
  const number = (key: string) => (typeof data[key] === 'number' ? (data[key] as number) : 0);
  const killed = data.killSwitch === true;
  return (
    <PageCard title="Now" description="Runs are recorded here and executed by the scheduler on the machine (ax schedule serve).">
      <div className="orch-facts">
        <Badge icon={data.orchestrationEnabled === true ? 'check' : 'circle-slash'} label={data.orchestrationEnabled === true ? 'orchestration on' : 'orchestration off on this machine'} tone={data.orchestrationEnabled === true ? 'ok' : 'warn'} />
        {killed && <Badge icon="error" label="kill switch on" tone="danger" />}
        <span>{number('running')} running</span>
        <span>{number('queued')} queued</span>
        <span>{number('waitingForApproval')} waiting for approval</span>
        <span>{number('recentFailures')} recent failures</span>
        <span>success {percent(typeof data.successRate === 'number' ? data.successRate : null)}</span>
        <span>known cost ${number('knownCostUsd').toFixed(2)}{number('runsWithUnknownCost') > 0 ? `, ${number('runsWithUnknownCost')} runs with unknown cost` : ''}</span>
        <Act label={killed ? 'Turn kill switch off' : 'Stop everything'}
          run={() => act({ action: 'killSwitch', state: killed ? 'off' : 'on' })}
          confirm={killed
            ? { title: 'Turn the kill switch off?', message: 'Queued and scheduled runs start again.', confirmLabel: 'Turn it off' }
            : { title: 'Stop everything?', message: 'The kill switch stops every running run and starts no new one until it is turned off.', confirmLabel: 'Stop everything' }} />
      </div>
    </PageCard>
  );
}

const AGENT_COLUMNS: readonly Column[] = [
  { key: 'name', label: 'Name', render: (value, row) => <span title={String(row.id)}>{value ?? row.id}</span> },
  { key: 'scope', label: 'Scope' },
  { key: 'vendor', label: 'Vendor' },
  { key: 'model', label: 'Model' },
  { key: 'status', label: 'Status', render: (value) => <State value={value} /> },
  { key: 'schedules', label: 'Schedules' },
  { key: 'lastRun', label: 'Last run', render: when },
  { key: 'nextRun', label: 'Next run', render: when },
  { key: 'successRate', label: 'Success', render: percent },
  { key: 'knownCostUsd', label: 'Known cost', render: (value) => cost(value) },
  { key: 'version', label: 'Version', render: (value) => (value === null ? '-' : `v${value}`) },
];

export function AgentsPage() {
  const query = useQuery(TOOL, { action: 'agents' }, { refreshMs: 15_000 });
  const act = useAction();
  const [open, setOpen] = useState<string | null>(null);
  const [editing, setEditing] = useState<string | 'new' | null>(null);
  return (
    <Frame title="Agents" about="Agents defined once in ax, for every vendor. Open one to see what it resolves to; edit its definition to store a new revision.">
      <Status />
      <PageCard title="Agents" description="Global agents are shared by every project on the machine."
        actions={<button type="button" className="btn btn-sm" onClick={() => setEditing('new')}>New agent</button>}>
        <Listing query={query} what="the agents" rows={agentRows} empty="No agents yet. Create one with `ax agent create` or install a template with `ax agent install`.">
          {(data) => {
            const rows = agentRows(data);
            return (
              <SortTable label="Agents" columns={AGENT_COLUMNS} rows={rows} initial="name" actions={(row) => (
                <>
                  <Act label="Open" of={String(row.id)} run={async () => { setOpen(String(row.id)); setEditing(null); }} />
                  {row.status === 'enabled' && <Act label="Run" of={String(row.id)} run={() => act({ action: 'runStart', id: row.id })} />}
                  {row.status !== 'archived' && <Act label={row.status === 'enabled' ? 'Disable' : 'Enable'} of={String(row.id)}
                    run={() => act({ action: row.status === 'enabled' ? 'agentDisable' : 'agentEnable', id: row.id })}
                    confirm={row.status === 'enabled' ? { title: `Disable ${String(row.id)}?`, message: 'Its schedules stop starting runs until it is enabled again.', confirmLabel: 'Disable' } : undefined} />}
                </>
              )} />
            );
          }}
        </Listing>
      </PageCard>
      {editing && <AgentEditor key={editing} id={editing === 'new' ? null : editing} onClose={() => setEditing(null)} />}
      {open && !editing && <AgentDetail key={open} id={open} onClose={() => setOpen(null)} onEdit={() => setEditing(open)} />}
    </Frame>
  );
}

const SCHEDULE_COLUMNS: readonly Column[] = [
  { key: 'id', label: 'Schedule' },
  { key: 'agent', label: 'Agent' },
  { key: 'trigger', label: 'Fires' },
  { key: 'status', label: 'Status', render: (value) => <State value={value} /> },
  { key: 'nextRun', label: 'Next run', render: when },
  { key: 'lastRun', label: 'Last run', render: when },
  { key: 'overlap', label: 'Overlap' },
  { key: 'missed', label: 'Missed' },
];

function NextTimes({ id }: { id: string }) {
  const query = useQuery(TOOL, { action: 'scheduleNext', id });
  const timesOf = (data: unknown) => {
    const times = ((data ?? null) as { times?: unknown } | null)?.times;
    return Array.isArray(times) ? times : [];
  };
  return (
    <PageCard title={`Next fire times of ${id}`}>
      <QueryView query={query} what="the fire times" lines={3} options={{ isEmpty: (data) => timesOf(data).length === 0 }}
        empty={<p className="hint">This schedule has no fire times of its own: it runs on an event, at startup or when triggered.</p>}>
        {(data) => <ol className="orch-times">{timesOf(data).map((time) => <li key={String(time)}>{when(typeof time === 'number' ? time : null)}</li>)}</ol>}
      </QueryView>
    </PageCard>
  );
}

export function SchedulesPage() {
  const query = useQuery(TOOL, { action: 'schedules' }, { refreshMs: 15_000 });
  const act = useAction();
  const [open, setOpen] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const agents = useQuery(TOOL, creating ? { action: 'agents' } : null);
  const names = agentRows(agents.result?.structuredContent ?? null).filter((row) => row.status !== 'archived').map((row) => String(row.id));
  return (
    <Frame title="Schedules" about="When agents run. A schedule is its own record; an agent can have several. New schedules are paused.">
      <PageCard title="Schedules" actions={<button type="button" className="btn btn-sm" onClick={() => setCreating(true)}>New schedule</button>}>
        <Listing query={query} what="the schedules" rows={scheduleRows} empty="No schedules yet. Create one with `ax schedule create`.">
          {(data) => {
            const rows = scheduleRows(data);
            return (
              <SortTable label="Schedules" columns={SCHEDULE_COLUMNS} rows={rows} initial="id" actions={(row) => (
                <>
                  <Act label="Next 10" of={String(row.id)} run={async () => setOpen(String(row.id))} />
                  <Act label={row.status === 'active' ? 'Pause' : 'Resume'} of={String(row.id)} run={() => act({ action: row.status === 'active' ? 'schedulePause' : 'scheduleResume', id: row.id })} />
                  <Act label="Run now" of={String(row.id)} run={() => act({ action: 'scheduleTrigger', id: row.id })} />
                </>
              )} />
            );
          }}
        </Listing>
      </PageCard>
      {creating && (agents.loading ? <Skeleton lines={4} /> : <ScheduleEditor key={names.join(',')} agents={names} onClose={() => setCreating(false)} />)}
      {open && <NextTimes id={open} />}
    </Frame>
  );
}

const RUN_COLUMNS: readonly Column[] = [
  { key: 'created', label: 'Started', render: when },
  { key: 'agent', label: 'Agent' },
  { key: 'state', label: 'State', render: (value) => <State value={value} /> },
  { key: 'trigger', label: 'Trigger' },
  { key: 'vendor', label: 'Vendor' },
  { key: 'attempt', label: 'Attempt' },
  { key: 'seconds', label: 'Seconds' },
  { key: 'costUsd', label: 'Cost', render: (value, row) => cost(value, row.costKind ?? null) },
  { key: 'error', label: 'Reason' },
];

function RunDetail({ id }: { id: string }) {
  const query = useQuery(TOOL, { action: 'run', id }, { refreshMs: 3_000 });
  return (
    <PageCard title={`Run ${id.slice(0, 8)}`} description="State changes and output. The output follows the run while it is going.">
      <QueryView query={query} what="this run" empty="" lines={4}>
        {(value) => {
          const data = (value ?? null) as { events?: unknown; logs?: unknown } | null;
          const events = Array.isArray(data?.events) ? (data.events as Record<string, unknown>[]) : [];
          const logs = Array.isArray(data?.logs) ? (data.logs as Record<string, unknown>[]) : [];
          return (
            <>
              <ol className="orch-times">
                {events.map((event) => <li key={String(event.seq)}>{when(typeof event.at === 'number' ? event.at : null)}: {String(event.to).replace(/_/g, ' ')}{event.message ? ` (${String(event.message)})` : ''}</li>)}
              </ol>
              <pre className="orch-log" aria-label="Output">{logs.length === 0 ? 'No output.' : logs.map((line) => String(line.text)).join('\n')}</pre>
            </>
          );
        }}
      </QueryView>
    </PageCard>
  );
}

export function RunsPage() {
  const query = useQuery(TOOL, { action: 'runs', limit: 100 }, { refreshMs: 5_000 });
  const act = useAction();
  const [open, setOpen] = useState<string | null>(null);
  return (
    <Frame title="Runs" about="Every run of every agent, newest first. A cost that the runtime did not report is shown as unknown.">
      <Status />
      <PageCard title="Runs">
        <Listing query={query} what="the runs" rows={runRows} empty="No runs yet.">
          {(data) => {
            const rows = runRows(data);
            return (
              <SortTable label="Runs" columns={RUN_COLUMNS} rows={rows} initial="created" actions={(row) => (
                <>
                  <Act label="Open" of={`run ${String(row.id).slice(0, 8)}`} run={async () => setOpen(String(row.id))} />
                  {row.state === 'waiting_for_approval' && <Act label="Approve" of={`run ${String(row.id).slice(0, 8)}`} run={() => act({ action: 'runApprove', id: row.id })}
                    confirm={{ title: `Approve the run of ${String(row.agent)}?`, message: 'The run starts with the permissions and budget of its agent.', confirmLabel: 'Approve' }} />}
                  {['queued', 'running', 'pending', 'preparing', 'waiting_for_approval'].includes(String(row.state)) && <Act label="Cancel" of={`run ${String(row.id).slice(0, 8)}`} run={() => act({ action: 'runCancel', id: row.id })}
                    confirm={{ title: `Cancel the run of ${String(row.agent)}?`, message: 'A running run is stopped; what it already did stays.', confirmLabel: 'Cancel the run' }} />}
                  {['failed', 'timed_out', 'interrupted'].includes(String(row.state)) && <Act label="Retry" of={`run ${String(row.id).slice(0, 8)}`} run={() => act({ action: 'runRetry', id: row.id })} />}
                </>
              )} />
            );
          }}
        </Listing>
      </PageCard>
      {open && <RunDetail id={open} />}
    </Frame>
  );
}

export function WorkflowsPage() {
  const flows = useQuery(TOOL, { action: 'workflows' });
  const runs = useQuery(TOOL, { action: 'workflowRuns', limit: 30 }, { refreshMs: 5_000 });
  const act = useAction();
  const [editing, setEditing] = useState<{ source: string | null } | null>(null);
  const sources = new Map<string, string>(
    (((flows.result?.structuredContent ?? null) as { workflows?: { workflow?: { id?: string } }[] } | null)?.workflows ?? [])
      .map((entry) => [String(entry.workflow?.id ?? ''), JSON.stringify(entry.workflow, null, 2)]),
  );
  return (
    <Frame title="Workflows" about="Several agents in a graph that ax has checked for cycles. Edit the source and see the graph beside it.">
      <PageCard title="Workflows" actions={<button type="button" className="btn btn-sm" onClick={() => setEditing({ source: null })}>New workflow</button>}>
        <Listing query={flows} what="the workflows" rows={workflowRows} empty="No workflows yet. Create one with `ax workflow create`.">
          {(data) => {
            const rows = workflowRows(data);
            return (
              <SortTable label="Workflows" initial="id" rows={rows}
                columns={[{ key: 'id', label: 'Workflow' }, { key: 'name', label: 'Name' }, { key: 'nodes', label: 'Nodes' }, { key: 'version', label: 'Version', render: (value) => `v${value}` }]}
                actions={(row) => (
                  <>
                    <Act label="Edit" of={String(row.id)} run={async () => setEditing({ source: sources.get(String(row.id)) ?? null })} />
                    <Act label="Start" of={String(row.id)} run={() => act({ action: 'workflowStart', id: row.id })} />
                  </>
                )} />
            );
          }}
        </Listing>
      </PageCard>
      {editing && <WorkflowEditor key={editing.source ?? 'new'} source={editing.source} onClose={() => setEditing(null)} />}
      <PageCard title="Workflow runs" description="Each node with its recorded state. An approval node waits for a person.">
        <Listing query={runs} what="the workflow runs" rows={workflowRunRows} empty="No workflow runs yet.">
          {(data) => {
            const rows = workflowRunRows(data);
            return (
              <ul className="orch-flows">
                {rows.map((run) => (
                  <li key={run.id}>
                    <div className="orch-facts">
                      <strong>{run.workflow}</strong> <State value={run.state} /> <span>{when(run.created)}</span>
                      {run.state === 'running' && <Act label="Cancel" of={`${run.workflow} run`} run={() => act({ action: 'workflowCancel', id: run.id })}
                        confirm={{ title: `Cancel this run of ${run.workflow}?`, message: 'Its running nodes are stopped and no further node starts.', confirmLabel: 'Cancel the run' }} />}
                    </div>
                    <ol className="orch-nodes">
                      {run.nodes.map((node) => (
                        <li key={node.node}>
                          <span className="mono">{node.node}</span> <State value={node.state} /> <span className="hint">{node.message}</span>
                          {node.state === 'waiting_for_approval' && <Act label="Approve" of={node.node} run={() => act({ action: 'workflowApprove', id: run.id, node: node.node })}
                            confirm={{ title: `Approve ${node.node}?`, message: 'The workflow goes on past this node.', confirmLabel: 'Approve' }} />}
                        </li>
                      ))}
                    </ol>
                  </li>
                ))}
              </ul>
            );
          }}
        </Listing>
      </PageCard>
    </Frame>
  );
}

export function WorkersPage() {
  const query = useQuery(TOOL, { action: 'workers' }, { refreshMs: 10_000 });
  const workersOf = (value: unknown) => {
    const data = (value ?? null) as { workers?: unknown } | null;
    return Array.isArray(data?.workers) ? (data.workers as Record<string, unknown>[]) : [];
  };
  return (
    <Frame title="Workers" about="What can execute runs. Today that is the machine that runs ax; remote workers are not available yet.">
      <PageCard title="Workers">
        <QueryView query={query} what="the workers" lines={3} empty="No worker reported" options={{ isEmpty: (data) => workersOf(data).length === 0 }}>
          {(value) => (
          <div className="orch-scroll">
          <table className="stg-table orch-table" aria-label="Workers">
            <thead><tr><th scope="col">Worker</th><th scope="col">System</th><th scope="col">Orchestration</th><th scope="col">Runtimes</th><th scope="col">Isolation</th></tr></thead>
            <tbody>
              {workersOf(value).map((worker) => {
                const runtimes = Array.isArray(worker.runtimes) ? (worker.runtimes as Record<string, unknown>[]) : [];
                return (
                  <tr key={String(worker.id)}>
                    <th scope="row">{String(worker.id)}</th>
                    <td>{String(worker.os)} {String(worker.arch)}</td>
                    <td><Badge icon={worker.orchestrationEnabled === true ? 'check' : 'circle-slash'} label={worker.orchestrationEnabled === true ? 'on' : 'off'} tone={worker.orchestrationEnabled === true ? 'ok' : 'warn'} /></td>
                    <td>{runtimes.length === 0 ? 'none found' : runtimes.map((runtime) => `${String(runtime.vendor)} ${String(runtime.version ?? '')}`.trim()).join(', ')}</td>
                    <td>{Array.isArray(worker.isolation) ? worker.isolation.join(', ') : '-'}</td>
                  </tr>
                );
              })}
            </tbody>
          </table>
          </div>
          )}
        </QueryView>
      </PageCard>
    </Frame>
  );
}

function Capability({ state }: { state: string }) {
  const known = CAPABILITY_STATES[state] ?? CAPABILITY_STATES.not_verified;
  return <Badge icon="circle-filled" label={known?.label ?? state} tone={known?.tone} />;
}

export function VendorsPage() {
  const query = useQuery(TOOL, { action: 'vendors' });
  const [open, setOpen] = useState<string | null>(null);
  return (
    <Frame title="Vendors" about="What ax can do with each vendor. A cell says supported only when there is a named source for it; everything else is not yet verified.">
      <PageCard title="Vendors">
        <Listing query={query} what="the vendor matrix" rows={(data) => vendorRows(data).vendors} empty="No vendor matrix.">
          {(data) => {
            const { capabilities, vendors } = vendorRows(data);
            const selected = vendors.find((vendor) => vendor.id === open);
            return (
              <>
                <div className="orch-scroll">
                  <table className="stg-table orch-table" aria-label="Vendors">
                    <thead><tr><th scope="col">Vendor</th><th scope="col">Agent files</th><th scope="col">Running agents</th><th scope="col">Adapter</th><th scope="col">On this machine</th><th scope="col"><span className="sr-only">Details</span></th></tr></thead>
                    <tbody>
                      {vendors.map((vendor) => (
                        <tr key={vendor.id}>
                          <th scope="row">{vendor.name}</th>
                          <td><Capability state={vendor.configuration} /></td>
                          <td><Capability state={vendor.runtime} /></td>
                          <td>{vendor.adapter ? 'yes' : 'no'}</td>
                          <td>{vendor.installed ?? (vendor.adapter ? 'not found' : 'not probed')}</td>
                          <td className="orch-actions"><Act label="Capabilities" of={vendor.name} run={async () => setOpen(vendor.id)} /></td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
                {selected && (
                  <section aria-label={`Capabilities of ${selected.name}`}>
                    <h3>{selected.name}</h3>
                    {selected.notes && <p className="hint">{selected.notes}</p>}
                    <ul className="orch-caps">
                      {capabilities.map((capability) => (
                        <li key={capability}><span>{capabilityLabel(capability)}</span> <Capability state={selected.capabilities[capability] ?? 'not_verified'} /></li>
                      ))}
                    </ul>
                  </section>
                )}
              </>
            );
          }}
        </Listing>
      </PageCard>
    </Frame>
  );
}
