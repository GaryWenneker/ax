import { useCallback, useMemo, useRef, useState, type ReactNode } from 'react';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import Badge from '../components/Badge';
import { ErrorState, QueryView } from '../components/QueryView';
import {
  calendar, CRON_PRESETS, describeCron, editedSchedule, EMPTY_SCHEDULE, parseSource, runRows, saveArgs, saveRefusal, scheduleBody, scheduleForm, scheduleProblems,
  scheduleRows, show, stateTone, when, workflowGraph, type ScheduleForm,
  agentRead, keptRead, readSaysOff,
} from '../orchestrationModel';
import { useQuery, useStore, useToast } from '../store/hooks';
import { Segmented } from '../ui/Controls';
import Dialog from '../ui/Dialog';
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

type Refusal = ReturnType<typeof saveRefusal>;

/**
 * Saves once at a time: `busy` while the call is in flight, and success only
 * when it was not refused. A refusal is kept to show beside the form, with
 * what to do for `exists` and `conflict` (AOO-07-05).
 */
function useSave(done: () => void) {
  const call = useCall();
  const store = useStore();
  const toast = useToast();
  const once = useOnce();
  const [refusal, setRefusal] = useState<Refusal | null>(null);
  const save = useCallback((args: Fields, said: string) => once.run(async () => {
    setRefusal(null);
    try {
      await call(args);
      toast('ok', said);
      store.invalidate([TOOL]);
      done();
    } catch (e) {
      const found = saveRefusal(e instanceof Error ? e.message : 'The change was refused');
      setRefusal(found);
      if (found.kind === 'other') toast('err', found.message);
    }
  }), [call, store, toast, done, once.run]);
  return { save, busy: once.busy, refusal, clearRefusal: () => setRefusal(null) };
}

/** A refused save beside its form: the server's words, what to do, and Reload for a conflict. */
function RefusalPanel({ refusal, onReload, reloading }: { refusal: Refusal | null; onReload?: (() => void) | undefined; reloading?: boolean }) {
  if (!refusal || refusal.kind === 'other') return null;
  return (
    <div className="orch-error" role="alert">
      <strong>{refusal.kind === 'exists' ? 'That id is taken' : 'A newer version is stored'}</strong>
      <p>{refusal.message}</p>
      <p>{refusal.advice}</p>
      {refusal.kind === 'conflict' && onReload && (
        <button type="button" className="btn btn-secondary btn-sm" disabled={reloading} aria-busy={reloading} onClick={onReload}>{reloading ? 'Reloading…' : 'Reload and compare'}</button>
      )}
    </div>
  );
}

/** After a reload: the stored version beside the draft, and a choice. The next save starts from the stored version. */
/** A reload gives the comparison only a good answer: a failed one would show old data as stored. */
/** Said above Save while the module is off: the draft stays and Save waits for the module. */
function OffNote({ stale }: { stale: boolean }) {
  // After a failed read the module state is the last one read, and said as such.
  return <p className="orch-degraded" role="status">{stale ? 'Orchestration was off at the last good read.' : 'Orchestration is off.'} The draft is kept here; it can be saved once the module is on again.</p>;
}

const goodAnswer = (answer: { isError: boolean } | null): boolean => answer !== null && !answer.isError;

/** A read that failed while a draft is open: said, and the draft stays. */
function ReadFailed({ what, failed }: { what: string; failed: string }) {
  return <p className="orch-degraded" role="alert">{what} could not be read again: {failed.replace(/[.\s]+$/, '')}. The draft is kept.</p>;
}

function CompareStored({ version, stored, onTake, onKeep }: { version: number | null; stored: string; onTake: () => void; onKeep: () => void }) {
  return (
    <section className="orch-compare" aria-label="Stored version">
      <h3>Stored now{version !== null ? ` (v${version})` : ''}</h3>
      <pre className="orch-log">{stored}</pre>
      <div className="orch-facts">
        <button type="button" className="btn btn-secondary btn-sm" onClick={onTake}>Take the stored version</button>
        <button type="button" className="btn btn-subtle btn-sm" onClick={onKeep}>Keep my changes</button>
      </div>
      <p className="hint">Keeping your changes saves them over v{version ?? '?'}.</p>
    </section>
  );
}

/**
 * Run and Start ask first, in a modal form (AOO-07-05): the prompt or input,
 * empty allowed. The call runs once; the dialog closes only when it was not refused.
 */
export function StartDialog({ title, label, field, hint, onStart, onClose }: {
  title: string; label: string; field: string; hint: string;
  onStart: (prompt: string) => Promise<boolean>;
  onClose: () => void;
}) {
  const [prompt, setPrompt] = useState('');
  const once = useOnce();
  return (
    <Dialog title={title} onClose={onClose}
      footer={
        <div className="admin-actions admin-actions--end">
          <button type="button" className="btn btn-subtle" onClick={onClose} disabled={once.busy}>Cancel</button>
          <button type="submit" form="start-form" className="btn" disabled={once.busy} aria-busy={once.busy}>{once.busy ? `${label}…` : label}</button>
        </div>
      }>
      <form id="start-form" onSubmit={(e) => { e.preventDefault(); void once.run(async () => { if (await onStart(prompt)) onClose(); }); }}>
        <label className="admin-field">
          <span className="admin-field-label">{field}</span>
          <textarea className="drawer-textarea" value={prompt} onChange={(e) => setPrompt(e.target.value)} autoFocus />
          <span className="admin-field-hint">{hint}</span>
        </label>
      </form>
    </Dialog>
  );
}

const NEW_AGENT = JSON.stringify({ id: 'my-agent', name: 'My agent', description: '', instructions: '', vendor: 'claude' }, null, 2);

/** The structured source of one agent. Saving stores a new revision. */
export function AgentEditor({ id, onClose, off: shellOff = false }: { id: string | null; onClose: () => void; off?: boolean }) {
  // While the module is off nothing is asked of the server; the draft stays.
  // It refreshes on its own, so it sees the module go off whichever tab is open below it.
  const existing = useQuery(TOOL, id && !shellOff ? { action: 'agent', id } : null, { refreshMs: 10_000 });
  // A new agent reads nothing stored; the templates read, again every 10 s, carries the module state.
  const templates = useQuery(TOOL, id || shellOff ? null : { action: 'templates' }, { refreshMs: 10_000 });
  const goodTemplates = useRef<unknown>(null);
  goodTemplates.current = keptRead(goodTemplates.current, templates.result);
  // The last good read: a failed refresh keeps the version, the comparison and the module state.
  const good = useRef<unknown>(null);
  good.current = keptRead(good.current, existing.result);
  const read = agentRead(good.current);
  const stored = read.definition;
  const storedVersion = read.version;
  const [draft, setDraft] = useState<string | null>(null);
  // The version this edit starts from; it moves only when the person chooses after a reload.
  const [base, setBase] = useState<number | null>(null);
  const [comparing, setComparing] = useState(false);
  // The same query refreshes elsewhere (the Run tab); the edit keeps the version and text it opened with.
  // Once: the pin runs while there is no draft yet, never over one.
  if (id && draft === null && storedVersion !== null) {
    setBase(storedVersion);
    setDraft(JSON.stringify(stored ?? null, null, 2));
  }
  const basedOn = base;
  const source = draft ?? (id ? (stored ? JSON.stringify(stored, null, 2) : '') : NEW_AGENT);
  const parsed = parseSource(source);
  const { save, busy, refusal, clearRefusal } = useSave(onClose);
  const reloading = useOnce();
  // The comparison opens only on a good answer: a failed reload would show the old version as stored.
  const reload = () => void reloading.run(async () => {
    if (goodAnswer(await existing.refetch())) setComparing(true);
  });
  const list = fields(goodTemplates.current).templates;
  const failed = shellOff ? null : id ? failureOf(existing) : goodTemplates.current !== null ? failureOf(templates) : null;
  // Off in this window (the shell) or elsewhere (a read marked with the module state).
  const off = shellOff || (id ? read.moduleOff : readSaysOff(goodTemplates.current));
  return (
    <PageCard title={id ? `Edit ${id}` : 'New agent'} description="The definition as JSON. Saving stores a new revision; nothing runs. Permissions that are not written here are not granted.">
      {/* Before the first read there is nothing to edit; after it, a failed refresh is a line and the draft stays. */}
      {id && failed && draft === null ? <><ErrorState title={`${id} could not be read`} message={failed} onRetry={existing.refetch} /><button type="button" className="btn btn-subtle btn-sm" onClick={onClose}>Close</button></>
        : id && draft === null ? <><Skeleton lines={8} /><button type="button" className="btn btn-subtle btn-sm" onClick={onClose}>Close</button></> : (
        <>
          <label className="admin-field">
            <span className="admin-field-label">Definition</span>
            {/* It opens where it was asked for and takes the focus (the Edit button goes away). */}
            <textarea className="drawer-textarea orch-source" spellCheck={false} autoFocus={id !== null} value={source} onChange={(e) => { setDraft(e.target.value); clearRefusal(); }} aria-invalid={parsed.error !== null} />
            <span className="admin-field-hint">{parsed.error ?? 'Valid JSON. The environment checks the fields, the references and that no layer widens a permission.'}</span>
          </label>
          <RefusalPanel refusal={refusal} onReload={id ? reload : undefined} reloading={reloading.busy} />
          {comparing && !failed && (
            <CompareStored version={storedVersion} stored={JSON.stringify(stored ?? null, null, 2)}
              onTake={() => { setDraft(JSON.stringify(stored ?? null, null, 2)); setBase(storedVersion); setComparing(false); clearRefusal(); }}
              onKeep={() => { setBase(storedVersion); setComparing(false); clearRefusal(); }} />
          )}
          {failed && <ReadFailed what={id ?? 'The templates'} failed={failed} />}
          {off && <OffNote stale={failed !== null} />}
          <div className="orch-facts">
            <button type="button" className="btn btn-sm" disabled={off || !parsed.value || busy || (id !== null && basedOn === null)} aria-busy={busy}
              onClick={() => void save(saveArgs('agentSave', parsed.value ?? {}, id ? basedOn : null), 'The agent was saved.')}>{busy ? 'Saving…' : 'Save'}</button>
            <button type="button" className="btn btn-subtle btn-sm" onClick={onClose}>Close</button>
          </div>
          {!id && !shellOff && goodTemplates.current === null && failureOf(templates) && <ErrorState title="The templates could not be read" message={failureOf(templates)} onRetry={templates.refetch} />}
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
                      <button type="button" className="btn btn-subtle btn-sm" disabled={off || busy} aria-label={`Install ${String(template.name)}`} onClick={() => void save({ action: 'templateInstall', id: template.id }, `${String(template.name)} was installed, disabled.`)}>Install</button>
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

export function Facts({ rows }: { rows: readonly (readonly [string, unknown])[] }) {
  return (
    <dl className="orch-dl">
      {rows.map(([label, value]) => (
        <div key={label}><dt>{label}</dt><dd>{show(value)}</dd></div>
      ))}
    </dl>
  );
}

const ZONES: readonly string[] = (() => {
  const supported = (Intl as unknown as { supportedValuesOf?: (key: string) => string[] }).supportedValuesOf;
  const zones = supported ? supported('timeZone') : [];
  return zones.includes('UTC') ? zones : ['UTC', ...zones];
})();

/** A schedule as a form, with what it means in words and when it would fire. */
export function ScheduleEditor({ agents, onClose, editId = null, agentsFailed = null }: { agents: readonly string[]; onClose: () => void; editId?: string | null; agentsFailed?: string | null }) {
  // An existing schedule is read from the list; its stored fields that the form does not show are kept.
  // It refreshes on its own, so it sees the module go off elsewhere; a new schedule reads it for that too.
  const list = useQuery(TOOL, { action: 'schedules' }, { refreshMs: 10_000 });
  // The last good read: the list refreshes elsewhere, and a refused refresh must not empty
  // the stored schedule, or a save would drop the fields the form does not show.
  const good = useRef<unknown>(null);
  good.current = keptRead(good.current, list.result);
  const schedules = fields(good.current).schedules;
  const entry = editId ? (Array.isArray(schedules) ? (schedules as unknown[]).map(fields).find((item) => fields(item.schedule).id === editId) : undefined) : undefined;
  // A new draft reads the list for the module state only; a failed refresh is said for it too.
  const failed = editId || good.current !== null ? failureOf(list) : null;
  const stored = entry ? entry.schedule : null;
  const storedVersion = entry && typeof entry.version === 'number' ? entry.version : null;
  const off = readSaysOff(good.current);
  const [form, setForm] = useState<ScheduleForm | null>(editId ? null : { ...EMPTY_SCHEDULE, agent: agents[0] ?? '' });
  const [base, setBase] = useState<number | null>(null);
  const [comparing, setComparing] = useState(false);
  const [preview, setPreview] = useState<{ times: number[]; error: string | null } | null>(null);
  const call = useCall();
  const { save, busy, refusal, clearRefusal } = useSave(onClose);
  const reloading = useOnce();
  if (editId && form === null) {
    if (failed && good.current === null) return <ErrorState title={`${editId} could not be read`} message={failed} onRetry={list.refetch} />;
    if (good.current === null) return <Skeleton lines={6} />;
    if (!stored) return <ErrorState title={`${editId} is not stored any more`} message="Another change removed it." />;
    setForm(scheduleForm(stored));
    setBase(storedVersion);
    return <Skeleton lines={6} />;
  }
  return <ScheduleFields form={form!} setForm={setForm} agents={editId ? [form!.agent] : agents} editId={editId} preview={preview} setPreview={setPreview}
    call={call} save={() => void save(editId ? saveArgs('scheduleSave', editedSchedule(stored, form!), base) : saveArgs('scheduleSave', scheduleBody(form!), null), editId ? 'The schedule was saved.' : 'The schedule was stored, paused.')}
    busy={busy} onClose={onClose} off={off}
    notice={<>
      {failed && <ReadFailed what={editId ?? 'The schedules'} failed={failed} />}
      {agentsFailed && <ReadFailed what="The agents" failed={agentsFailed} />}
      {off && <OffNote stale={failed !== null} />}
    </>}
    refusalPanel={<>
      <RefusalPanel refusal={refusal} onReload={editId ? () => void reloading.run(async () => { if (goodAnswer(await list.refetch())) setComparing(true); }) : undefined} reloading={reloading.busy} />
    </>}
    compare={comparing && stored && !failed ? (
      <CompareStored version={storedVersion} stored={JSON.stringify(stored, null, 2)}
        onTake={() => { setForm(scheduleForm(stored)); setBase(storedVersion); setComparing(false); clearRefusal(); setPreview(null); }}
        onKeep={() => { setBase(storedVersion); setComparing(false); clearRefusal(); }} />
    ) : null}
    onChange={clearRefusal} />;
}

function ScheduleFields({ form, setForm, agents, editId, preview, setPreview, call, save, busy, onClose, off, notice, refusalPanel, compare, onChange }: {
  form: ScheduleForm;
  setForm: (update: (old: ScheduleForm | null) => ScheduleForm | null) => void;
  agents: readonly string[];
  editId: string | null;
  preview: { times: number[]; error: string | null } | null;
  setPreview: (preview: { times: number[]; error: string | null } | null) => void;
  call: (args: Fields) => Promise<Fields>;
  save: () => void;
  busy: boolean;
  onClose: () => void;
  off: boolean;
  notice: ReactNode;
  refusalPanel: ReactNode;
  compare: ReactNode;
  onChange: () => void;
}) {
  const checking = useOnce();
  const set = <K extends keyof ScheduleForm>(key: K, value: ScheduleForm[K]) => { setForm((old) => (old ? { ...old, [key]: value } : old)); setPreview(null); onChange(); };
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
    <PageCard title={editId ? `Edit ${editId}` : 'New schedule'} description={editId ? 'Saving stores a new version. Fields this form does not show stay as they are.' : 'A schedule is stored paused. Resume it when it is right.'}>
      <div className="admin-form orch-form">
        <label className="admin-field"><span className="admin-field-label">Id</span><input className="settings-input" value={form.id} disabled={editId !== null} onChange={(e) => set('id', e.target.value)} placeholder="nightly-review" /></label>
        <label className="admin-field"><span className="admin-field-label">Agent</span>
          <select className="settings-input" value={form.agent} onChange={(e) => set('agent', e.target.value)}>{/* The select shows what the form holds: no agent yet is an option of its own, so a later list can be chosen from. */}
            {!form.agent && <option value="">Choose an agent</option>}
            {(form.agent && !agents.includes(form.agent) ? [form.agent, ...agents] : agents).map((agent) => <option key={agent}>{agent}</option>)}</select>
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
        {form.kind === 'once' && <label className="admin-field"><span className="admin-field-label">At</span><input className="settings-input" type="datetime-local" value={form.at} onChange={(e) => set('at', e.target.value)} /><span className="admin-field-hint">On the clock of the timezone below ({form.timezone}).</span></label>}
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
      {notice}
      <div className="orch-facts">
        <button type="button" className="btn btn-secondary btn-sm" disabled={problems.length > 0 || checking.busy} aria-busy={checking.busy} onClick={() => void check()}>{checking.busy ? 'Checking…' : 'Check and preview'}</button>
        <button type="button" className="btn btn-sm" disabled={off || problems.length > 0 || preview === null || preview.error !== null || busy} aria-busy={busy} onClick={save}>{busy ? 'Saving…' : 'Save'}</button>
        <button type="button" className="btn btn-subtle btn-sm" onClick={onClose}>Close</button>
      </div>
      {refusalPanel}
      {compare}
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
export function WorkflowEditor({ source: initial, version = null, onClose }: { source: string | null; version?: number | null; onClose: () => void }) {
  const [source, setSource] = useState(initial ?? NEW_WORKFLOW);
  const [verdict, setVerdict] = useState<string | null>(null);
  const [base, setBase] = useState<number | null>(version);
  const parsed = parseSource(source);
  const graph = workflowGraph(parsed.value);
  const call = useCall();
  const { save, busy, refusal, clearRefusal } = useSave(onClose);
  const editing = initial !== null;
  const editId = editing ? String(fields(parseSource(initial).value).id ?? '') : null;
  // It refreshes on its own, so it sees the module go off elsewhere; a new workflow reads it for that too.
  const list = useQuery(TOOL, { action: 'workflows' }, { refreshMs: 10_000 });
  const good = useRef<unknown>(null);
  good.current = keptRead(good.current, list.result);
  const off = readSaysOff(good.current);
  const failed = editing || good.current !== null ? failureOf(list) : null;
  const [comparing, setComparing] = useState(false);
  const stored = fields(good.current).workflows;
  const latest = editing ? (Array.isArray(stored) ? (stored as unknown[]).map(fields).find((entry) => fields(entry.workflow).id === editId) : undefined) : undefined;
  const latestVersion = latest && typeof latest.version === 'number' ? latest.version : null;
  const reloading = useOnce();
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
          <textarea className="drawer-textarea orch-source" spellCheck={false} value={source} onChange={(e) => { setSource(e.target.value); setVerdict(null); clearRefusal(); }} aria-invalid={parsed.error !== null} />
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
      {failed && <ReadFailed what={editId || 'The workflows'} failed={failed} />}
      {off && <OffNote stale={failed !== null} />}
      <div className="orch-facts">
        <button type="button" className="btn btn-secondary btn-sm" disabled={!parsed.value || graph.error !== null || checking.busy} aria-busy={checking.busy} onClick={() => void check()}>{checking.busy ? 'Validating…' : 'Validate'}</button>
        <button type="button" className="btn btn-sm" disabled={off || !parsed.value || graph.error !== null || busy || (editing && base === null)} aria-busy={busy}
          onClick={() => void save(saveArgs('workflowSave', parsed.value ?? {}, editing ? base : null), 'The workflow was stored as a new version.')}>{busy ? 'Saving…' : 'Save'}</button>
        <button type="button" className="btn btn-subtle btn-sm" onClick={onClose}>Close</button>
      </div>
      <RefusalPanel refusal={refusal} reloading={reloading.busy}
        onReload={editing ? () => void reloading.run(async () => { if (goodAnswer(await list.refetch())) setComparing(true); }) : undefined} />
      {comparing && latest && !failed && (
        <CompareStored version={latestVersion} stored={JSON.stringify(latest.workflow ?? null, null, 2)}
          onTake={() => { setSource(JSON.stringify(latest.workflow ?? null, null, 2)); setBase(latestVersion); setComparing(false); clearRefusal(); }}
          onKeep={() => { setBase(latestVersion); setComparing(false); clearRefusal(); }} />
      )}
    </PageCard>
  );
}
