import Codicon from '../ui/Icon';
import { useState } from 'react';
import { useActiveConnection } from '../activeConnection';
import { callTool } from '../api';
import DataTable, { type DataColumn } from '../components/DataTable';
import { OffPanel, QueryView } from '../components/QueryView';
import { runTabsState, type AgentPageTab } from '../agentPageModel';
import { cost, runRows, runsPageOf, scheduleRows, when, type Row } from '../orchestrationModel';
import { useQuery } from '../store/hooks';
import { useMorePages } from '../ui/InfiniteScroll';
import { PageEmpty } from '../ui/Layout';
import { RunDetail, short, State, time, useTruthfulSchedules } from './orchestration';
import { NextRunCell, ScheduleActions, ScheduleDetail, ScheduleStatus } from './orchestrationScheduling';
import { Facts, ScheduleDialog } from './orchestrationEditors';
import { RunDialog } from './runDialog';

// The run tabs of the one Agents page (SPEC-07 U6). They read and change
// through `ax_orchestration`; with the module off they show the off panel and
// call nothing (C1, SPEC-02 B23).

const TOOL = 'ax_orchestration';
type Fields = Record<string, unknown>;
const fields = (value: unknown): Fields => (typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Fields) : {});

export interface RunTabsProps {
  id: string;
  /** On Definition only an open run settings draft is shown, so the tab does not throw it away. */
  tab: AgentPageTab;
  /** The connection offers `ax_orchestration` (the admin grant). */
  tool: boolean;
  /** The module is on: the shell shows its pages. */
  module: boolean;
  /** A global agent: run, read, but no change from here (SPEC-05 X18). */
  global: boolean;
}

export function AgentRunTabs({ id, tab, tool, module, global }: RunTabsProps) {
  const state = runTabsState({ tool, module });
  // The definition is edited in the structured editor on the Definition tab (SPEC-08 U1).
  if (tab === 'Definition') return null;
  if (state === 'no-grant') {
    return <PageEmpty title="Runs need the admin grant"><span>This connection cannot read or start runs. Connect with a key that has the admin grant.</span></PageEmpty>;
  }
  if (state === 'off') return <><OffPanel message="Agent orchestration is off, so this agent has no runs or schedules here." /></>;
  return (
    <>
      {tab === 'Run' ? <RunTab id={id} global={global} />
        : tab === 'Schedules' ? <SchedulesTab id={id} />
        : tab === 'History' ? <HistoryTab id={id} />
        : <LogsTab id={id} />}
    </>
  );
}

/** How the agent runs (what it resolves to), Run, and its latest run as it goes. */
function RunTab({ id, global }: { id: string; global: boolean }) {
  const query = useQuery(TOOL, { action: 'agent', id }, { refreshMs: 10_000 });
  // The run dialog (SPEC-08 U9) checks the stored definition and previews the prompt before Start.
  const [starting, setStarting] = useState<{ vendor: string | null; definition: Fields } | null>(null);
  return (
    <>
    {starting && <RunDialog id={id} agentVendor={starting.vendor} definition={starting.definition} onClose={() => setStarting(null)} />}
    <QueryView query={query} what={`the run settings of ${id}`} empty="" lines={6}>
      {(value) => {
        const data = fields(value);
        const record = fields(data.agent);
        const definition = fields(record.definition);
        const resolved = fields(data.resolved);
        const permissions = fields(resolved.permissions);
        const budget = fields(resolved.budget);
        const policy = fields(resolved.executionPolicy);
        const memory = fields(resolved.memory);
        const tools = fields(resolved.tools);
        const runs = runRows({ runs: data.runs });
        const latest = runs[0];
        const enabled = record.enabled === true;
        return (
          <div className="orch-tab">
            {typeof data.resolveError === 'string' && <p className="orch-degraded" role="alert">This agent cannot be resolved: {data.resolveError}</p>}
            <div className="orch-facts">
              <State value={enabled ? 'enabled' : 'disabled'} />
              {enabled
                ? <button type="button" className="btn btn-subtle btn-sm" aria-label={`Run ${id}`} onClick={() => setStarting({ vendor: typeof resolved.vendor === 'string' ? resolved.vendor : null, definition })}>Run</button>
                : <span className="hint">Switch the agent on to run it.</span>}
            </div>
            {global && <p className="hint" role="note">Global agents are changed on the machine (ax agent …). From here they can be read and run.</p>}
            <h3>What it runs with</h3>
            <Facts rows={[
              ['Vendor', resolved.vendor], ['Model', resolved.model], ['Fallbacks', resolved.fallbacks], ['Version', record.version],
              ['Parent', definition.parent], ['Layers', Array.isArray(resolved.layers) ? resolved.layers.map((layer) => `${String(fields(layer).kind)} ${String(fields(layer).id)} v${String(fields(layer).version)}`) : null],
              ['Skills', resolved.skills], ['Rules', resolved.rules], ['Tools allowed', tools.allow ?? 'no allowlist'], ['Tools denied', tools.deny],
              ['Memory scopes', memory.scopes], ['Specs', resolved.specs], ['Plans', resolved.plans],
              ['Filesystem', permissions.filesystem], ['Network', permissions.network], ['Git commit', permissions.gitCommit], ['Git push', permissions.gitPush],
              ['Deployment', permissions.deploy], ['Requires approval', policy.requiresApproval],
              ['Most cost per run (USD)', budget.maxCostUsd ?? 'no limit'], ['Most turns', budget.maxTurns ?? 'no limit'], ['Timeout (seconds)', policy.timeoutSecs ?? 'default'],
            ]} />
            <h3>Latest run</h3>
            {latest
              ? <><p className="hint">{when(latest.created ?? null)}, {String(latest.trigger)}: <State value={latest.state} /> {cost(latest.costUsd ?? null, latest.costKind ?? null)}</p><RunDetail key={latest.id} id={latest.id} /></>
              : <p className="hint">No runs yet.</p>}
          </div>
        );
      }}
    </QueryView>
    </>
  );
}

const SCHEDULE_COLUMNS: readonly DataColumn<Row>[] = [
  { key: 'id', label: 'Schedule', search: true },
  { key: 'trigger', label: 'Fires', search: true },
  { key: 'status', label: 'Status', filter: true, render: (row) => <ScheduleStatus row={row} /> },
  { key: 'nextRun', label: 'Next run', render: (row) => <NextRunCell row={row} /> },
  { key: 'lastRun', label: 'Last run', render: time('lastRun') },
];

function SchedulesTab({ id }: { id: string }) {
  const query = useQuery(TOOL, { action: 'schedules' }, { refreshMs: 15_000 });
  const [creating, setCreating] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);
  const truthful = useTruthfulSchedules();
  const mine = (data: unknown) => truthful(scheduleRows(data).filter((row) => row.agent === id));
  return (
    <div className="orch-tab">
      <div className="orch-facts">
        {!creating && <button type="button" className="btn btn-secondary btn-sm orch-tab-action" onClick={() => setCreating(true)}><Codicon name="add" /> New schedule</button>}
      </div>
      {creating && <ScheduleDialog agents={[id]} onClose={() => setCreating(false)} />}
      {editing && <ScheduleDialog key={editing} agents={[]} editId={editing} onClose={() => setEditing(null)} />}
      <QueryView query={query} what="the schedules" lines={3} empty={`No schedules for ${id}. New schedules are paused.`}
        options={{ isEmpty: (data) => mine(data).length === 0 }}>
        {(data) => (
          <DataTable label={`Schedules of ${id}`} what="schedules" rows={mine(data)} columns={SCHEDULE_COLUMNS} initialSort="id" rowName={(row) => row.id}
            detail={(row) => <ScheduleDetail row={row} />}
            actions={(row) => <ScheduleActions row={row} onEdit={() => { setEditing(row.id); setCreating(false); }} />} />
        )}
      </QueryView>
    </div>
  );
}

const REVISION_COLUMNS: readonly DataColumn<Row>[] = [
  { key: 'version', label: 'Version', render: (row) => `v${String(row.version)}` },
  { key: 'source', label: 'Source', filter: true },
  { key: 'actor', label: 'By', filter: true, search: true },
  { key: 'createdAt', label: 'At', render: time('createdAt') },
];

const revisionsOf = (data: unknown): Row[] => {
  const list = fields(data).revisions;
  return (Array.isArray(list) ? list : []).map((item) => {
    const revision = fields(item);
    const version = typeof revision.version === 'number' ? revision.version : null;
    return {
      id: String(version), version,
      source: typeof revision.source === 'string' ? revision.source : null,
      actor: typeof revision.actor === 'string' ? revision.actor : null,
      createdAt: typeof revision.createdAt === 'number' ? revision.createdAt : null,
    };
  });
};

/** Every stored revision of the definition, newest first; runs record the version they ran. */
function HistoryTab({ id }: { id: string }) {
  const query = useQuery(TOOL, { action: 'agentHistory', id });
  return (
    <QueryView query={query} what="the versions" lines={3} empty="No versions recorded." options={{ isEmpty: (data) => revisionsOf(data).length === 0 }}>
      {(data) => <DataTable label={`Versions of ${id}`} what="versions" rows={revisionsOf(data)} columns={REVISION_COLUMNS} initialSort="version" initialDescending rowName={(row) => `version ${String(row.version)}`} />}
    </QueryView>
  );
}

const RUN_COLUMNS: readonly DataColumn<Row>[] = [
  { key: 'created', label: 'Started', render: time('created') },
  { key: 'state', label: 'State', filter: true, render: (row) => <State value={row.state} /> },
  { key: 'trigger', label: 'Trigger', filter: true },
  { key: 'attempt', label: 'Attempt' },
  { key: 'seconds', label: 'Seconds' },
  { key: 'costUsd', label: 'Cost', render: (row) => cost(row.costUsd ?? null, row.costKind ?? null) },
  { key: 'error', label: 'Reason', search: true },
];

const LOG_LIMIT = 100;

/** The agent's runs; open one for its state changes and output. */
function LogsTab({ id }: { id: string }) {
  const connection = useActiveConnection();
  const args = { action: 'runs', id, limit: LOG_LIMIT };
  const query = useQuery(TOOL, args, { refreshMs: 5_000 });
  const first = runsPageOf(query.result && !query.result.isError ? query.result.structuredContent : null);
  // Older runs are read with the cursor of the page before, as the table is scrolled.
  const older = useMorePages<Row, string>(id, first.nextCursor, async (cursor) => {
    const result = await callTool(connection.id, TOOL, { ...args, cursor });
    if (result.isError) throw new Error(result.text || 'The environment refused the call');
    const page = runsPageOf(result.structuredContent);
    return { rows: page.rows, next: page.nextCursor };
  });
  const loaded = (data: unknown): Row[] => {
    const seen = new Set<string>();
    return [...runRows(data), ...older.rows].filter((row) => !seen.has(row.id) && Boolean(seen.add(row.id)));
  };
  return (
    <QueryView query={query} what="the runs" lines={4} keepLastRead empty={`${id} has not run yet.`} options={{ isEmpty: (data) => runRows(data).length === 0 }}>
      {(data) => (
        <DataTable label={`Runs of ${id}`} what="runs" rows={loaded(data)} columns={RUN_COLUMNS} initialSort="created" initialDescending
          more={{ more: older.more, loading: older.loading, error: older.error, onMore: older.loadMore }}
          rowName={(row) => `run ${short(row.id)}`} detail={(row) => <RunDetail id={row.id} />} />
      )}
    </QueryView>
  );
}
