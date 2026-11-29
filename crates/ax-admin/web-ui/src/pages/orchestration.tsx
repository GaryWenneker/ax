import { useCallback, useState, type ReactNode } from 'react';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import Badge from '../components/Badge';
import { Frame } from '../components/cards';
import {
  agentRows, CAPABILITY_STATES, capabilityLabel, cost, percent, runRows, scheduleRows, sortRows, stateTone,
  vendorRows, when, workflowRows, workflowRunRows, type Cell, type Row,
} from '../orchestrationModel';
import { useQuery, useStore, useToast } from '../store/hooks';
import { PageCard, PageEmpty, Skeleton } from '../ui/Layout';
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

/** Runs one changing action, says what happened, and reloads the lists. */
function useAction() {
  const connection = useActiveConnection();
  const store = useStore();
  const toast = useToast();
  return useCallback(async (args: Record<string, unknown>) => {
    try {
      const result = await callTool(connection.id, TOOL, args);
      if (result.isError) throw new Error(result.text || 'The environment refused the change');
      toast('ok', result.text || 'Done');
      store.invalidate([TOOL]);
    } catch (e) {
      toast('err', e instanceof Error ? e.message : 'The change was refused');
    }
  }, [connection.id, store, toast]);
}

function Act({ label, onClick }: { label: string; onClick: () => void }) {
  return <button type="button" className="btn btn-subtle btn-sm" onClick={onClick}>{label}</button>;
}

function Listing({ query, empty, children }: { query: ReturnType<typeof useQuery>; empty: string; children: (data: unknown) => ReactNode | null }) {
  if (query.loading) return <Skeleton lines={6} />;
  if (query.error) return <p className="hint" role="alert">{query.error}</p>;
  const body = children(query.result?.structuredContent ?? null);
  return body ?? <PageEmpty title={empty} />;
}

function Status() {
  const query = useQuery(TOOL, { action: 'overview' }, { refreshMs: 10_000 });
  const act = useAction();
  const data = (query.result?.structuredContent ?? null) as Record<string, unknown> | null;
  if (!data) return null;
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
        <Act label={killed ? 'Turn kill switch off' : 'Stop everything'} onClick={() => void act({ action: 'killSwitch', state: killed ? 'off' : 'on' })} />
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
        <Listing query={query} empty="No agents yet. Create one with `ax agent create` or install a template with `ax agent install`.">
          {(data) => {
            const rows = agentRows(data);
            return rows.length === 0 ? null : (
              <SortTable label="Agents" columns={AGENT_COLUMNS} rows={rows} initial="name" actions={(row) => (
                <>
                  <Act label="Open" onClick={() => { setOpen(String(row.id)); setEditing(null); }} />
                  {row.status === 'enabled' && <Act label="Run" onClick={() => void act({ action: 'runStart', id: row.id })} />}
                  {row.status !== 'archived' && <Act label={row.status === 'enabled' ? 'Disable' : 'Enable'} onClick={() => void act({ action: row.status === 'enabled' ? 'agentDisable' : 'agentEnable', id: row.id })} />}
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
  const times = ((query.result?.structuredContent ?? null) as { times?: unknown } | null)?.times;
  if (!Array.isArray(times)) return null;
  return (
    <PageCard title={`Next fire times of ${id}`}>
      {times.length === 0 ? <p className="hint">This schedule has no fire times of its own: it runs on an event, at startup or when triggered.</p> : (
        <ol className="orch-times">{times.map((time) => <li key={String(time)}>{when(typeof time === 'number' ? time : null)}</li>)}</ol>
      )}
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
        <Listing query={query} empty="No schedules yet. Create one with `ax schedule create`.">
          {(data) => {
            const rows = scheduleRows(data);
            return rows.length === 0 ? null : (
              <SortTable label="Schedules" columns={SCHEDULE_COLUMNS} rows={rows} initial="id" actions={(row) => (
                <>
                  <Act label="Next 10" onClick={() => setOpen(String(row.id))} />
                  <Act label={row.status === 'active' ? 'Pause' : 'Resume'} onClick={() => void act({ action: row.status === 'active' ? 'schedulePause' : 'scheduleResume', id: row.id })} />
                  <Act label="Run now" onClick={() => void act({ action: 'scheduleTrigger', id: row.id })} />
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
  const data = (query.result?.structuredContent ?? null) as { events?: unknown; logs?: unknown } | null;
  const events = Array.isArray(data?.events) ? (data.events as Record<string, unknown>[]) : [];
  const logs = Array.isArray(data?.logs) ? (data.logs as Record<string, unknown>[]) : [];
  return (
    <PageCard title={`Run ${id.slice(0, 8)}`} description="State changes and output. The output follows the run while it is going.">
      <ol className="orch-times">
        {events.map((event) => <li key={String(event.seq)}>{when(typeof event.at === 'number' ? event.at : null)}: {String(event.to).replace(/_/g, ' ')}{event.message ? ` (${String(event.message)})` : ''}</li>)}
      </ol>
      <pre className="orch-log" aria-label="Output">{logs.length === 0 ? 'No output.' : logs.map((line) => String(line.text)).join('\n')}</pre>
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
        <Listing query={query} empty="No runs yet.">
          {(data) => {
            const rows = runRows(data);
            return rows.length === 0 ? null : (
              <SortTable label="Runs" columns={RUN_COLUMNS} rows={rows} initial="created" actions={(row) => (
                <>
                  <Act label="Open" onClick={() => setOpen(String(row.id))} />
                  {row.state === 'waiting_for_approval' && <Act label="Approve" onClick={() => void act({ action: 'runApprove', id: row.id })} />}
                  {['queued', 'running', 'pending', 'waiting_for_approval', 'paused'].includes(String(row.state)) && <Act label="Cancel" onClick={() => void act({ action: 'runCancel', id: row.id })} />}
                  {['failed', 'timed_out', 'interrupted'].includes(String(row.state)) && <Act label="Retry" onClick={() => void act({ action: 'runRetry', id: row.id })} />}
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
        <Listing query={flows} empty="No workflows yet. Create one with `ax workflow create`.">
          {(data) => {
            const rows = workflowRows(data);
            return rows.length === 0 ? null : (
              <SortTable label="Workflows" initial="id" rows={rows}
                columns={[{ key: 'id', label: 'Workflow' }, { key: 'name', label: 'Name' }, { key: 'nodes', label: 'Nodes' }, { key: 'version', label: 'Version', render: (value) => `v${value}` }]}
                actions={(row) => (
                  <>
                    <Act label="Edit" onClick={() => setEditing({ source: sources.get(String(row.id)) ?? null })} />
                    <Act label="Start" onClick={() => void act({ action: 'workflowStart', id: row.id })} />
                  </>
                )} />
            );
          }}
        </Listing>
      </PageCard>
      {editing && <WorkflowEditor key={editing.source ?? 'new'} source={editing.source} onClose={() => setEditing(null)} />}
      <PageCard title="Workflow runs" description="Each node with its recorded state. An approval node waits for a person.">
        <Listing query={runs} empty="No workflow runs yet.">
          {(data) => {
            const rows = workflowRunRows(data);
            return rows.length === 0 ? null : (
              <ul className="orch-flows">
                {rows.map((run) => (
                  <li key={run.id}>
                    <div className="orch-facts">
                      <strong>{run.workflow}</strong> <State value={run.state} /> <span>{when(run.created)}</span>
                      {run.state === 'running' && <Act label="Cancel" onClick={() => void act({ action: 'workflowCancel', id: run.id })} />}
                    </div>
                    <ol className="orch-nodes">
                      {run.nodes.map((node) => (
                        <li key={node.node}>
                          <span className="mono">{node.node}</span> <State value={node.state} /> <span className="hint">{node.message}</span>
                          {node.state === 'waiting_for_approval' && <Act label="Approve" onClick={() => void act({ action: 'workflowApprove', id: run.id, node: node.node })} />}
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
  const data = (query.result?.structuredContent ?? null) as { workers?: unknown } | null;
  const workers = Array.isArray(data?.workers) ? (data.workers as Record<string, unknown>[]) : [];
  return (
    <Frame title="Workers" about="What can execute runs. Today that is the machine that runs ax; remote workers are not available yet.">
      <PageCard title="Workers">
        {query.loading ? <Skeleton lines={3} /> : workers.length === 0 ? <PageEmpty title="No worker reported" /> : (
          <table className="stg-table orch-table" aria-label="Workers">
            <thead><tr><th scope="col">Worker</th><th scope="col">System</th><th scope="col">Orchestration</th><th scope="col">Runtimes</th><th scope="col">Isolation</th></tr></thead>
            <tbody>
              {workers.map((worker) => {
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
        )}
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
        <Listing query={query} empty="No vendor matrix.">
          {(data) => {
            const { capabilities, vendors } = vendorRows(data);
            if (vendors.length === 0) return null;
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
                          <td className="orch-actions"><Act label="Capabilities" onClick={() => setOpen(vendor.id)} /></td>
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
