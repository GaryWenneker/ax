import { useCallback, useMemo, useState } from 'react';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import Badge from '../components/Badge';
import { ErrorState, QueryView } from '../components/QueryView';
import {
  AGENT_TABS, calendar, CRON_PRESETS, describeCron, EMPTY_SCHEDULE, parseSource, runRows, scheduleBody, scheduleProblems,
  scheduleRows, show, stateTone, when, workflowGraph, type AgentTab, type ScheduleForm,
} from '../orchestrationModel';
import { useQuery, useStore, useToast } from '../store/hooks';
import { Segmented } from '../ui/Controls';
import { PageCard, Skeleton } from '../ui/Layout';
import { useOnce } from '../useOnce';
import { failureOf } from '../viewState';

const TOOL = 'ax_orchestration';
type Fields = Record<string, unknown>;
const fields = (value: unknown): Fields => (typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Fields) : {});

/** Calls the tool and returns its structured answer; a refusal is thrown with its words. */
function useCall() {
  const connection = useActiveConnection();
  return useCallback(async (args: Fields): Promise<Fields> => {
    const result = await callTool(connection.id, TOOL, args);
    if (result.isError) throw new Error(result.text || 'The environment refused the request');
    return fields(result.structuredContent);
  }, [connection.id]);
}

/** Saves once at a time: `busy` while the call is in flight, and success only when it was not refused. */
function useSave(done: () => void) {
  const call = useCall();
  const store = useStore();
  const toast = useToast();
  const once = useOnce();
  const save = useCallback((args: Fields, said: string) => once.run(async () => {
    try {
      await call(args);
      toast('ok', said);
      store.invalidate([TOOL]);
      done();
    } catch (e) {
      toast('err', e instanceof Error ? e.message : 'The change was refused');
    }
  }), [call, store, toast, done, once.run]);
  return { save, busy: once.busy };
}

const NEW_AGENT = JSON.stringify({ id: 'my-agent', name: 'My agent', description: '', instructions: '', vendor: 'claude' }, null, 2);

/** The structured source of one agent. Saving stores a new revision. */
export function AgentEditor({ id, onClose }: { id: string | null; onClose: () => void }) {
  const existing = useQuery(TOOL, id ? { action: 'agent', id } : null);
  const templates = useQuery(TOOL, id ? null : { action: 'templates' });
  const stored = fields(fields(existing.result?.structuredContent).agent).definition;
  const [draft, setDraft] = useState<string | null>(null);
  const source = draft ?? (id ? (stored ? JSON.stringify(stored, null, 2) : '') : NEW_AGENT);
  const parsed = parseSource(source);
  const { save, busy } = useSave(onClose);
  const list = fields(templates.result?.structuredContent).templates;
  const failed = id ? failureOf(existing) : null;
  return (
    <PageCard title={id ? `Edit ${id}` : 'New agent'} description="The definition as JSON. Saving stores a new revision; nothing runs. Permissions that are not written here are not granted.">
      {failed ? <ErrorState title={`${id} could not be read`} message={failed} onRetry={existing.refetch} /> : id && !existing.result ? <Skeleton lines={8} /> : (
        <>
          <label className="admin-field">
            <span className="admin-field-label">Definition</span>
            <textarea className="drawer-textarea orch-source" spellCheck={false} value={source} onChange={(e) => setDraft(e.target.value)} aria-invalid={parsed.error !== null} />
            <span className="admin-field-hint">{parsed.error ?? 'Valid JSON. The environment checks the fields, the references and that no layer widens a permission.'}</span>
          </label>
          <div className="orch-facts">
            <button type="button" className="btn btn-sm" disabled={!parsed.value || busy} aria-busy={busy} onClick={() => void save({ action: 'agentSave', body: parsed.value }, 'The agent was saved.')}>{busy ? 'Saving…' : 'Save'}</button>
            <button type="button" className="btn btn-subtle btn-sm" onClick={onClose}>Close</button>
          </div>
          {!id && failureOf(templates) && <ErrorState title="The templates could not be read" message={failureOf(templates)} onRetry={templates.refetch} />}
          {!id && Array.isArray(list) && (
            <section aria-label="Templates">
              <h3>Or start from a template</h3>
              <p className="hint">A template is installed disabled, with no vendor, no permissions and no budget.</p>
              <ul className="orch-caps">
                {list.map((item) => {
                  const template = fields(item);
                  return (
                    <li key={String(template.id)}>
                      <span><strong>{String(template.name)}</strong> <span className="hint">{String(template.description)}</span></span>
                      <button type="button" className="btn btn-subtle btn-sm" disabled={busy} aria-label={`Install ${String(template.name)}`} onClick={() => void save({ action: 'templateInstall', id: template.id }, `${String(template.name)} was installed, disabled.`)}>Install</button>
                    </li>
                  );
                })}
              </ul>
            </section>
          )}
        </>
      )}
    </PageCard>
  );
}

function Facts({ rows }: { rows: readonly (readonly [string, unknown])[] }) {
  return (
    <dl className="orch-dl">
      {rows.map(([label, value]) => (
        <div key={label}><dt>{label}</dt><dd>{show(value)}</dd></div>
      ))}
    </dl>
  );
}

/** One agent in ten tabs. Everything shown is what the environment resolved. */
export function AgentDetail({ id, onClose, onEdit }: { id: string; onClose: () => void; onEdit: () => void }) {
  const [tab, setTab] = useState<AgentTab>('Overview');
  const query = useQuery(TOOL, { action: 'agent', id }, { refreshMs: 10_000 });
  const versions = useQuery(TOOL, tab === 'Versions' ? { action: 'agentHistory', id } : null);
  const schedules = useQuery(TOOL, tab === 'Scheduling' ? { action: 'schedules' } : null);
  const data = fields(query.result?.structuredContent);
  const record = fields(data.agent);
  const definition = fields(record.definition);
  const resolved = fields(data.resolved);
  const runs = useMemo(() => runRows({ runs: data.runs }), [data.runs]);
  const lastRun = runs[0] ? String(runs[0].id) : null;
  const log = useQuery(TOOL, tab === 'Logs' && lastRun ? { action: 'run', id: lastRun } : null, { refreshMs: 5_000 });
  const permissions = fields(resolved.permissions);
  const budget = fields(resolved.budget);
  const policy = fields(resolved.executionPolicy);
  const memory = fields(resolved.memory);
  const tools = fields(resolved.tools);
  return (
    <PageCard title={String(definition.name ?? id)} description={String(definition.description ?? '')}
      actions={<><button type="button" className="btn btn-subtle btn-sm" onClick={onEdit}>Edit</button><button type="button" className="btn btn-subtle btn-sm" onClick={onClose}>Close</button></>}>
      <Segmented label="Agent" value={tab} options={AGENT_TABS} onChange={setTab} />
      {failureOf(query) ? <ErrorState title={`${id} could not be read`} message={failureOf(query)} onRetry={query.refetch} /> : !query.result ? <Skeleton lines={6} /> : (
        <div className="orch-tab">
          {typeof data.resolveError === 'string' && <p className="hint" role="alert">This agent cannot be resolved: {data.resolveError}</p>}
          {tab === 'Overview' && <Facts rows={[['Id', id], ['Scope', record.scope], ['Version', record.version], ['Enabled', record.enabled], ['Vendor', resolved.vendor], ['Model', resolved.model], ['Fallbacks', resolved.fallbacks], ['Parent', definition.parent], ['Cloned from', record.clonedFrom], ['Layers', Array.isArray(resolved.layers) ? resolved.layers.map((layer) => `${String(fields(layer).kind)} ${String(fields(layer).id)} v${String(fields(layer).version)}`) : null]]} />}
          {tab === 'Instructions' && <pre className="orch-log">{String(resolved.instructions ?? '') || 'No instructions.'}</pre>}
          {tab === 'Context' && <Facts rows={[['Memory scopes', memory.scopes], ['Memory tags', memory.tags], ['Most memories', memory.maxItems], ['Specs', resolved.specs], ['Plans', resolved.plans]]} />}
          {tab === 'Skills & Rules' && <Facts rows={[['Skills', resolved.skills], ['Rules', resolved.rules], ['Tools allowed', tools.allow ?? 'no allowlist'], ['Tools denied', tools.deny]]} />}
          {tab === 'Scheduling' && (
            <QueryView query={schedules} what="the schedules" lines={3} empty="No schedules for this agent."
              options={{ isEmpty: (value) => scheduleRows(value).filter((row) => row.agent === id).length === 0 }}>
              {(value) => (
                <ul className="orch-caps">
                  {scheduleRows(value).filter((row) => row.agent === id).map((row) => (
                    <li key={String(row.id)}><span>{String(row.id)}: {String(row.trigger)}</span> <span>{String(row.status)}, next {when(row.nextRun ?? null)}</span></li>
                  ))}
                </ul>
              )}
            </QueryView>
          )}
          {tab === 'Permissions' && <Facts rows={[['Filesystem', permissions.filesystem], ['Network', permissions.network], ['Git commit', permissions.gitCommit], ['Git push', permissions.gitPush], ['Git branches', permissions.gitBranches], ['Deployment', permissions.deploy], ['Requires approval', policy.requiresApproval]]} />}
          {tab === 'Budget' && <Facts rows={[['Most cost per run (USD)', budget.maxCostUsd ?? 'no limit'], ['Most turns', budget.maxTurns ?? 'no limit'], ['Most input tokens', budget.maxInputTokens ?? 'no limit'], ['Most output tokens', budget.maxOutputTokens ?? 'no limit'], ['Most seconds', budget.maxDurationSecs ?? 'no limit'], ['Timeout (seconds)', policy.timeoutSecs ?? 'default'], ['Retries', policy.maxRetries ?? 0]]} />}
          {tab === 'History' && (
            <ul className="orch-caps">
              {runs.length === 0 ? <li>No runs yet.</li> : runs.map((run) => (
                <li key={String(run.id)}><span>{when(run.created ?? null)} ({String(run.trigger)})</span> <Badge icon="circle-filled" label={String(run.state).replace(/_/g, ' ')} tone={stateTone(String(run.state))} /></li>
              ))}
            </ul>
          )}
          {tab === 'Logs' && (lastRun ? (
            <QueryView query={log} what="the last run" lines={4} empty="">
              {(value) => {
                const lines = Array.isArray(fields(value).logs) ? (fields(value).logs as Fields[]) : [];
                return <pre className="orch-log">{lines.map((line) => String(line.text)).join('\n') || 'The last run wrote no output.'}</pre>;
              }}
            </QueryView>
          ) : <p className="hint">No runs yet.</p>)}
          {tab === 'Versions' && (
            <QueryView query={versions} what="the versions" lines={3} empty="No versions recorded."
              options={{ isEmpty: (value) => !Array.isArray(fields(value).revisions) || (fields(value).revisions as unknown[]).length === 0 }}>
              {(value) => (
                <ul className="orch-caps">
                  {(fields(value).revisions as Fields[]).map((revision) => (
                    <li key={String(revision.version)}><span>v{String(revision.version)} ({String(revision.source)}) by {String(revision.actor)}</span> <span>{when(typeof revision.createdAt === 'number' ? revision.createdAt : null)}</span></li>
                  ))}
                </ul>
              )}
            </QueryView>
          )}
        </div>
      )}
    </PageCard>
  );
}

const ZONES: readonly string[] = (() => {
  const supported = (Intl as unknown as { supportedValuesOf?: (key: string) => string[] }).supportedValuesOf;
  const zones = supported ? supported('timeZone') : [];
  return zones.includes('UTC') ? zones : ['UTC', ...zones];
})();

/** A schedule as a form, with what it means in words and when it would fire. */
export function ScheduleEditor({ agents, onClose }: { agents: readonly string[]; onClose: () => void }) {
  const [form, setForm] = useState<ScheduleForm>({ ...EMPTY_SCHEDULE, agent: agents[0] ?? '' });
  const [preview, setPreview] = useState<{ times: number[]; error: string | null } | null>(null);
  const call = useCall();
  const { save, busy } = useSave(onClose);
  const checking = useOnce();
  const set = <K extends keyof ScheduleForm>(key: K, value: ScheduleForm[K]) => { setForm((old) => ({ ...old, [key]: value })); setPreview(null); };
  const problems = scheduleProblems(form);
  const check = () => checking.run(async () => {
    try {
      const answer = await call({ action: 'schedulePreview', body: scheduleBody(form) });
      setPreview({ times: Array.isArray(answer.times) ? answer.times.filter((t): t is number => typeof t === 'number') : [], error: null });
    } catch (e) {
      setPreview({ times: [], error: e instanceof Error ? e.message : 'The schedule was refused' });
    }
  });
  return (
    <PageCard title="New schedule" description="A schedule is stored paused. Resume it when it is right.">
      <div className="admin-form orch-form">
        <label className="admin-field"><span className="admin-field-label">Id</span><input className="settings-input" value={form.id} onChange={(e) => set('id', e.target.value)} placeholder="nightly-review" /></label>
        <label className="admin-field"><span className="admin-field-label">Agent</span>
          <select className="settings-input" value={form.agent} onChange={(e) => set('agent', e.target.value)}>{agents.map((agent) => <option key={agent}>{agent}</option>)}</select>
        </label>
        <div className="admin-field"><span className="admin-field-label">Fires</span>
          <Segmented label="Trigger" value={form.kind} options={['cron', 'interval', 'once', 'event', 'startup', 'manual'] as const} onChange={(kind) => set('kind', kind)} />
        </div>
        {form.kind === 'cron' && (
          <>
            <label className="admin-field"><span className="admin-field-label">Cron expression</span>
              <input className="settings-input mono" value={form.expression} onChange={(e) => set('expression', e.target.value)} />
              <span className="admin-field-hint">{describeCron(form.expression)}</span>
            </label>
            <div className="orch-facts" role="group" aria-label="Common schedules">
              {CRON_PRESETS.map((preset) => <button key={preset.expression} type="button" className="btn btn-subtle btn-sm" onClick={() => set('expression', preset.expression)}>{preset.label}</button>)}
            </div>
          </>
        )}
        {form.kind === 'interval' && <label className="admin-field"><span className="admin-field-label">Every (minutes)</span><input className="settings-input" type="number" min={1} value={form.everyMinutes} onChange={(e) => set('everyMinutes', Number(e.target.value))} /></label>}
        {form.kind === 'once' && <label className="admin-field"><span className="admin-field-label">At</span><input className="settings-input" type="datetime-local" value={form.at} onChange={(e) => set('at', e.target.value)} /></label>}
        {form.kind === 'event' && <label className="admin-field"><span className="admin-field-label">Event type</span><input className="settings-input mono" value={form.eventType} onChange={(e) => set('eventType', e.target.value)} /><span className="admin-field-hint">For example git.commit, spec.updated, plan.updated, memory.changed, run.completed. The agent's own events do not trigger it again.</span></label>}
        <label className="admin-field"><span className="admin-field-label">Timezone</span>
          <select className="settings-input" value={form.timezone} onChange={(e) => set('timezone', e.target.value)}>{ZONES.map((zone) => <option key={zone}>{zone}</option>)}</select>
        </label>
        <label className="admin-field"><span className="admin-field-label">While the previous run is going</span>
          <select className="settings-input" value={form.overlap} onChange={(e) => set('overlap', e.target.value)}><option value="skip">skip this one</option><option value="queue">queue it</option><option value="replace">replace the previous run</option><option value="parallel">run in parallel</option></select>
        </label>
        <label className="admin-field"><span className="admin-field-label">After the scheduler was down</span>
          <select className="settings-input" value={form.missed} onChange={(e) => set('missed', e.target.value)}><option value="skip">skip what was missed</option><option value="runOnce">run once</option><option value="catchUp">catch up (bounded)</option><option value="reschedule">start again from now</option></select>
        </label>
        <label className="admin-field"><span className="admin-field-label">Prompt</span><textarea className="drawer-textarea" value={form.prompt} onChange={(e) => set('prompt', e.target.value)} /></label>
      </div>
      {problems.length > 0 && <ul className="hint">{problems.map((problem) => <li key={problem}>{problem}</li>)}</ul>}
      <div className="orch-facts">
        <button type="button" className="btn btn-secondary btn-sm" disabled={problems.length > 0 || checking.busy} aria-busy={checking.busy} onClick={() => void check()}>{checking.busy ? 'Checking…' : 'Check and preview'}</button>
        <button type="button" className="btn btn-sm" disabled={problems.length > 0 || preview === null || preview.error !== null || busy} aria-busy={busy} onClick={() => void save({ action: 'scheduleSave', body: scheduleBody(form) }, 'The schedule was stored, paused.')}>{busy ? 'Saving…' : 'Save'}</button>
        <button type="button" className="btn btn-subtle btn-sm" onClick={onClose}>Close</button>
      </div>
      {preview?.error && <p className="hint" role="alert">{preview.error}</p>}
      {preview && !preview.error && (
        <section aria-label="Preview">
          <h3>Next ten</h3>
          {preview.times.length === 0 ? <p className="hint">No fire times of its own: it runs on an event, at startup or when triggered.</p> : (
            <>
              <ol className="orch-times">{preview.times.slice(0, 10).map((time) => <li key={time}>{when(time)}</li>)}</ol>
              <h3>Calendar</h3>
              <ul className="orch-calendar">{calendar(preview.times).map((day) => <li key={day.day}><strong>{day.day}</strong><span>{day.times.join('  ')}</span></li>)}</ul>
            </>
          )}
        </section>
      )}
    </PageCard>
  );
}

const NEW_WORKFLOW = JSON.stringify({ id: 'review-flow', name: 'Review', nodes: [{ id: 'review', kind: 'agent', agent: 'reviewer', prompt: 'Review {{input}}' }, { id: 'gate', kind: 'approval', needs: ['review'] }] }, null, 2);

/** A workflow as its source and, beside it, the graph that source describes. */
export function WorkflowEditor({ source: initial, onClose }: { source: string | null; onClose: () => void }) {
  const [source, setSource] = useState(initial ?? NEW_WORKFLOW);
  const [verdict, setVerdict] = useState<string | null>(null);
  const parsed = parseSource(source);
  const graph = workflowGraph(parsed.value);
  const call = useCall();
  const { save, busy } = useSave(onClose);
  const checking = useOnce();
  const check = () => checking.run(async () => {
    try {
      const answer = await call({ action: 'workflowValidate', body: parsed.value });
      setVerdict(`Valid. Order: ${Array.isArray(answer.order) ? answer.order.join(', ') : ''}`);
    } catch (e) {
      setVerdict(e instanceof Error ? e.message : 'The workflow was refused');
    }
  });
  const W = 150; const H = 44; const GX = 50; const GY = 18;
  const x = (column: number) => column * (W + GX) + 4;
  const y = (row: number) => row * (H + GY) + 4;
  const place = new Map(graph.nodes.map((node) => [node.id, node]));
  return (
    <PageCard title="Workflow" description="Nodes with the same needs run in parallel; an approval node waits for a person. The graph follows the source as you type.">
      <div className="orch-editor">
        <label className="admin-field">
          <span className="admin-field-label">Source</span>
          <textarea className="drawer-textarea orch-source" spellCheck={false} value={source} onChange={(e) => { setSource(e.target.value); setVerdict(null); }} aria-invalid={parsed.error !== null} />
          <span className="admin-field-hint">{parsed.error ?? graph.error ?? `${graph.nodes.length} nodes in ${graph.columns} steps.`}</span>
        </label>
        <div className="orch-scroll" aria-label="Graph">
          {graph.nodes.length > 0 && (
            <svg className="orch-graph" width={graph.columns * (W + GX)} height={graph.rows * (H + GY)} role="img" aria-label={`Graph of ${graph.nodes.length} nodes`}>
              {graph.nodes.flatMap((node) => node.needs.map((need) => {
                const from = place.get(need);
                return from ? <line key={`${need}-${node.id}`} x1={x(from.column) + W} y1={y(from.row) + H / 2} x2={x(node.column)} y2={y(node.row) + H / 2} className="orch-edge" /> : null;
              }))}
              {graph.nodes.map((node) => (
                <g key={node.id} transform={`translate(${x(node.column)},${y(node.row)})`}>
                  <rect width={W} height={H} className={`orch-node orch-node--${node.kind}`} />
                  <text x={8} y={18} className="orch-node-id">{node.id}</text>
                  <text x={8} y={34} className="orch-node-kind">{node.label}</text>
                </g>
              ))}
            </svg>
          )}
        </div>
      </div>
      {verdict && <p className="hint" role="status">{verdict}</p>}
      <div className="orch-facts">
        <button type="button" className="btn btn-secondary btn-sm" disabled={!parsed.value || graph.error !== null || checking.busy} aria-busy={checking.busy} onClick={() => void check()}>{checking.busy ? 'Validating…' : 'Validate'}</button>
        <button type="button" className="btn btn-sm" disabled={!parsed.value || graph.error !== null || busy} aria-busy={busy} onClick={() => void save({ action: 'workflowSave', body: parsed.value }, 'The workflow was stored as a new version.')}>{busy ? 'Saving…' : 'Save'}</button>
        <button type="button" className="btn btn-subtle btn-sm" onClick={onClose}>Close</button>
      </div>
    </PageCard>
  );
}
