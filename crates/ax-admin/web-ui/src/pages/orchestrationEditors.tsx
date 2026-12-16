import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import { ErrorState } from '../components/QueryView';
import {
  calendar, CRON_PRESETS, CUSTOM_EVENT, describeCron, EMPTY_SCHEDULE, eventTypeChoice, eventTypeFromChoice, eventTypesOf, KNOWN_EVENT_TYPES,
  parseSource, saveArgs, saveRefusal, scheduleForm, scheduleProblems, scheduleSendBody, show, when, type ScheduleForm,
  keptRead, readSaysOff, currentPreview, workflowChoices, workflowTriggers, scheduleContextOf, scheduleStatusBadge, type WorkflowChoice, legacyEventTypeNote, noFireTimeText, OVERDUE_TEXT, previewKeyOf, previewTimesOf, zonedToUtc, zoneOptions, CALENDAR_HINT, type HeldSchedulePreview,
} from '../orchestrationModel';
import { LIMIT_NOTICE_CLEAR_MS, limitNotice } from '../workflowRunModel';
import { useQuery, useStore, useToast } from '../store/hooks';
import { Segmented } from '../ui/Controls';
import Dialog from '../ui/Dialog';
import { PageCard, Skeleton } from '../ui/Layout';
import Blade from '../ui/Blade';
import { useLatest, useOnce } from '../useOnce';
import { canonical, designEdges, designNodes, fromSource, problemsOf, problemText, shownWorkflow, toSource, workflowIdProblem, workflowSaveArgs, type Problem, type ShownWorkflow, type SourceFormat, type WorkflowDoc } from '../workflowDesign';
import { WorkflowDesigner } from './workflowDesigner';
import { failureOf } from '../viewState';
import Code from '../components/Code';
import { VirtualItems } from '../ui/VirtualList';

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
function useSave(done: () => void, { inline = false }: { inline?: boolean } = {}) {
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
      // A form that says every refusal beside itself does not say it twice.
      if (found.kind === 'other' && !inline) toast('err', found.message);
    }
  }), [call, store, toast, done, once.run, inline]);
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

/** A save the server refused for another reason (a field out of bounds): its words, beside the kept draft (SPEC-09 error cases). */
function OtherRefusal({ refusal, what = 'schedule', advice = 'The draft is kept: change the field it names and check again.' }: { refusal: Refusal | null; what?: string; advice?: string }) {
  if (!refusal || refusal.kind !== 'other') return null;
  return (
    <div className="orch-error" role="alert">
      <strong>The {what} was not saved</strong>
      <p>{refusal.message}</p>
      <p>{advice}</p>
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

function CompareStored({ version, stored, note, onTake, onKeep, disabled = false }: { version: number | null; stored: string; note?: ReactNode; onTake: () => void; onKeep: () => void; disabled?: boolean }) {
  return (
    <section className="orch-compare" aria-label="Stored version">
      <h3>Stored now{version !== null ? ` (v${version})` : ''}</h3>
      <Code className="orch-log" text={stored} />
      {note}
      <div className="orch-facts">
        <button type="button" className="btn btn-secondary btn-sm" disabled={disabled} onClick={onTake}>Take the stored version</button>
        <button type="button" className="btn btn-subtle btn-sm" disabled={disabled} onClick={onKeep}>Keep my changes</button>
      </div>
      <p className="hint">Keeping your changes saves them over v{version ?? '?'}.</p>
    </section>
  );
}

/**
 * Run and Start ask first, in a modal form (AOO-07-05): the prompt or input,
 * empty allowed. The call runs once; the dialog closes only when it was not refused.
 */
export function StartDialog({ title, label, field, hint, count, over, error = null, onStart, onClose }: {
  title: string; label: string; field: string; hint: string;
  /** How much of the field's limit is used, said under it. */
  count?: ((text: string) => string) | undefined;
  /**
   * How far the text is over its limit, empty while it fits. While it is
   * over, the action is held and this is shown under the field, which it
   * describes. The polite live region says only the crossings of the limit
   * (review 10-R7, finding 2). The field itself never cuts what is typed or
   * pasted (review 10-R6, finding 1).
   */
  over?: ((text: string) => string) | undefined;
  /** Why the last answer was refused: said in the dialog, which stays open with the text. */
  error?: string | null | undefined;
  onStart: (prompt: string) => Promise<boolean>;
  onClose: () => void;
}) {
  const [prompt, setPrompt] = useState('');
  const [notice, setNotice] = useState('');
  const once = useOnce();
  const overId = useId();
  const tooLong = over ? over(prompt) : '';
  const change = (next: string) => {
    if (over) {
      const said = limitNotice(over(prompt) !== '', over(next) !== '', label);
      if (said !== null) setNotice(said);
    }
    setPrompt(next);
  };
  // Back within the limit is said once, then the live region clears; going
  // over again replaces it at once, and "held" stays while the text is over.
  useEffect(() => {
    if (!notice || tooLong) return undefined;
    const timer = window.setTimeout(() => setNotice(''), LIMIT_NOTICE_CLEAR_MS);
    return () => window.clearTimeout(timer);
  }, [notice, tooLong]);
  return (
    <Dialog title={title} onClose={onClose}
      footer={
        <div className="admin-actions admin-actions--end">
          <button type="button" className="btn btn-subtle" onClick={onClose} disabled={once.busy}>Cancel</button>
          <button type="submit" form="start-form" className="btn" disabled={once.busy || tooLong !== ''} aria-busy={once.busy}>{once.busy ? `${label}…` : label}</button>
        </div>
      }>
      <form id="start-form" className="dialog-pad" onSubmit={(e) => { e.preventDefault(); if (tooLong) return; void once.run(async () => { if (await onStart(prompt)) onClose(); }); }}>
        <label className="admin-field">
          <span className="admin-field-label">{field}</span>
          <textarea className="drawer-textarea" value={prompt} aria-invalid={tooLong ? true : undefined} aria-describedby={tooLong ? overId : undefined} onChange={(e) => change(e.target.value)} autoFocus />
          <span className="admin-field-hint">{hint}{count && <> <span data-field="count">{count(prompt)}</span></>}</span>
        </label>
        {tooLong && <p className="orch-error" id={overId} data-field="over-by"><strong>Too long:</strong> {tooLong} Shorten it to {label.toLowerCase()}.</p>}
        {over && <div className="sr-only" aria-live="polite" data-field="over">{notice}</div>}
        {error && <p className="orch-error" role="alert"><strong>Refused:</strong> {error}</p>}
      </form>
    </Dialog>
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

/** One fire time: your time, then the schedule's own clock beside it (SPEC-09 G8): the drawer's and the editor's lists. */
export function FireTime({ at, local, overdue = false }: { at: number; local: string; overdue?: boolean }) {
  return <li>{when(at)} <span className="hint">your time</span>{local && <> · <span className="mono">{local}</span></>}{overdue && <span className="hint" data-field="overdue"> ({OVERDUE_TEXT})</span>}</li>;
}

/** What an open schedule form holds that is not saved, and whether its save is in flight. */
export interface ScheduleFormState { changed: boolean; busy: boolean }

/**
 * A schedule as a form, with what it means in words and when it would fire. `bare` leaves
 * out the card, for a dialog that holds it: `onCancel` is its Cancel, `onState` says what it holds.
 */
export function ScheduleEditor({ agents, onClose, editId = null, agentsFailed = null, bare = false, onCancel, onState, workflowTarget = false }: {
  agents: readonly string[];
  /** Offers a workflow as what the schedule starts (SPEC-10 U2), with a picker of the stored workflows. */
  workflowTarget?: boolean;
  /** Called after a save, and by Close unless `onCancel` is given. */
  onClose: () => void;
  editId?: string | null;
  agentsFailed?: string | null;
  bare?: boolean;
  onCancel?: () => void;
  onState?: (state: ScheduleFormState) => void;
}) {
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
  // The stored workflows for the target picker (SPEC-10 U2); a failed read is said, never an empty list.
  const flows = useQuery(TOOL, workflowTarget ? { action: 'workflows' } : null, { maxAgeMs: 0, refreshMs: 30_000 });
  const goodFlows = useRef<unknown>(null);
  goodFlows.current = keptRead(goodFlows.current, flows.result);
  const flowsFailed = workflowTarget ? failureOf(flows) : null;
  const workflows = goodFlows.current === null ? null : workflowChoices(goodFlows.current);
  const [form, setForm] = useState<ScheduleForm | null>(editId ? null : { ...EMPTY_SCHEDULE, agent: agents[0] ?? '' });
  // The form as opened or last taken from the stored schedule: a form that differs from it has changes.
  const [opened, setOpened] = useState<ScheduleForm | null>(form);
  const [base, setBase] = useState<number | null>(null);
  const [comparing, setComparing] = useState(false);
  const [preview, setPreview] = useState<HeldSchedulePreview | null>(null);
  const call = useCall();
  const { save, busy, refusal, clearRefusal } = useSave(onClose, { inline: true });
  const reloading = useOnce();
  const changed = form !== null && JSON.stringify(form) !== JSON.stringify(opened);
  // Said in the same commit, so an Escape right after a key or the Save click sees it (a passive effect lags).
  useLayoutEffect(() => { onState?.({ changed, busy }); }, [onState, changed, busy]);
  if (editId && form === null) {
    if (failed && good.current === null) return <ErrorState title={`${editId} could not be read`} message={failed} onRetry={list.refetch} />;
    if (good.current === null) return <Skeleton lines={6} />;
    if (!stored) return <ErrorState title={`${editId} is not stored any more`} message="Another change removed it." />;
    setForm(scheduleForm(stored));
    setOpened(scheduleForm(stored));
    setBase(storedVersion);
    return <Skeleton lines={6} />;
  }
  // Save and Check and preview send the same body, so the preview is of what is stored (review 09-8 F3).
  const edit = editId ? { stored } : null;
  const sendBody = (f: ScheduleForm) => scheduleSendBody(f, edit);
  return <ScheduleFields edit={edit} form={form!} setForm={setForm} agents={editId ? [form!.agent] : agents} editId={editId}
    targets={workflowTarget || form!.target === 'workflow' ? { workflows, failed: flowsFailed } : null} storedZone={opened?.timezone ?? ''} preview={preview} setPreview={setPreview}
    call={call} sendBody={sendBody} save={() => void save(saveArgs('scheduleSave', sendBody(form!), editId ? base : null), editId ? 'The schedule was saved.' : 'The schedule was stored, paused.')}
    busy={busy} onClose={onCancel ?? onClose} bare={bare} off={off}
    notice={<>
      {failed && <ReadFailed what={editId ?? 'The schedules'} failed={failed} />}
      {agentsFailed && <ReadFailed what="The agents" failed={agentsFailed} />}
      {flowsFailed && (form!.target === 'workflow' || workflows !== null) && <ReadFailed what="The workflows" failed={flowsFailed} />}
      {off && <OffNote stale={failed !== null} />}
    </>}
    refusalPanel={<>
      <RefusalPanel refusal={refusal} onReload={editId ? () => void reloading.run(async () => { if (goodAnswer(await list.refetch())) setComparing(true); }) : undefined} reloading={reloading.busy} />
      <OtherRefusal refusal={refusal} />
    </>}
    compare={comparing && stored && !failed ? (
      <CompareStored version={storedVersion} stored={JSON.stringify(stored, null, 2)}
        onTake={() => { setForm(scheduleForm(stored)); setOpened(scheduleForm(stored)); setBase(storedVersion); setComparing(false); clearRefusal(); setPreview(null); }}
        onKeep={() => { setBase(storedVersion); setComparing(false); clearRefusal(); }} />
    ) : null}
    onChange={clearRefusal} />;
}

type SetField = <K extends keyof ScheduleForm>(key: K, value: ScheduleForm[K]) => void;

/** A number typed as text: an invalid one keeps its text and is named under the form. */
function NumberField({ label, hint, value, placeholder, onChange }: { label: string; hint?: string; value: string; placeholder: string; onChange: (value: string) => void }) {
  return (
    <label className="admin-field"><span className="admin-field-label">{label}</span>
      <input className="settings-input" inputMode="numeric" value={value} placeholder={placeholder} onChange={(e) => onChange(e.target.value)} />
      {hint && <span className="admin-field-hint">{hint}</span>}
    </label>
  );
}

/**
 * The fields of an event trigger (SPEC-09 U1, G2, G13): the type from what ax records or a
 * labelled custom one, filter rows, and the safeguards with their defaults as placeholders.
 */
function EventFields({ form, set }: { form: ScheduleForm; set: SetField }) {
  const read = useQuery(TOOL, { action: 'eventTypes' }, { maxAgeMs: 300_000 });
  const failed = failureOf(read);
  const known = eventTypesOf(read.result && !read.result.isError ? read.result.structuredContent : null);
  // Until the list is read, or when it cannot be, the types this admin knows (the same eight).
  const types = known.types.length > 0 ? known.types : KNOWN_EVENT_TYPES.map((type) => ({ type, description: '', reserved: true }));
  const { choice, customName, legacy } = eventTypeChoice(form.eventType);
  const chosen = types.find((t) => t.type === choice);
  // Review 09-1 finding 6: a stored type that is no longer accepted is shown as it is, and said.
  const legacyNote = legacyEventTypeNote(form.eventType);
  const rows = form.filter;
  const setRow = (index: number, patch: Partial<{ key: string; value: string }>) => set('filter', rows.map((row, i) => (i === index ? { ...row, ...patch } : row)));
  return (
    <>
      <label className="admin-field"><span className="admin-field-label">Event type</span>
        <select className="settings-input" value={choice} onChange={(e) => set('eventType', eventTypeFromChoice(e.target.value, customName))}>
          {legacy && <option value={choice}>{choice} (no longer accepted)</option>}
          {types.map((t) => <option key={t.type} value={t.type}>{t.type}</option>)}
          <option value={CUSTOM_EVENT}>Custom (ax event emit custom.…)</option>
        </select>
        {legacyNote ? <span className="orch-error" role="alert">{legacyNote}</span> : (
          <span className="admin-field-hint">{choice === CUSTOM_EVENT
            ? (known.custom || 'A custom type is recorded from outside ax with `ax event emit custom.<name>`; its source is shown as external.')
            : (chosen?.description || 'Recorded by ax itself.')}</span>
        )}
      </label>
      {failed && <ErrorState title="The event types could not be read" message={`${failed} The list holds the types this admin knows.`} onRetry={read.refetch} />}
      {choice === CUSTOM_EVENT && (
        <label className="admin-field"><span className="admin-field-label">Custom event name</span>
          <input className="settings-input mono" value={customName} placeholder="deploy" onChange={(e) => set('eventType', eventTypeFromChoice(CUSTOM_EVENT, e.target.value))} />
          <span className="admin-field-hint">The type is custom.{customName || '<name>'}: a-z, 0-9, dot, dash and underscore.</span>
        </label>
      )}
      <fieldset className="admin-field orch-filter">
        <legend className="admin-field-label">Payload filter</legend>
        {rows.length === 0 && <p className="hint">No filter: every event of this type counts.</p>}
        {rows.map((row, index) => (
          <div key={index} className="orch-filter-row">
            <input className="settings-input mono" aria-label={`Filter key ${index + 1}`} placeholder="repo.branch" value={row.key} onChange={(e) => setRow(index, { key: e.target.value })} />
            <span aria-hidden="true">=</span>
            <input className="settings-input" aria-label={`Filter value ${index + 1}`} placeholder="main" value={row.value} onChange={(e) => setRow(index, { value: e.target.value })} />
            <button type="button" className="btn btn-subtle btn-sm" aria-label={`Remove filter row ${index + 1}`} onClick={() => set('filter', rows.filter((_, i) => i !== index))}>Remove</button>
          </div>
        ))}
        <button type="button" className="btn btn-subtle btn-sm" disabled={rows.length >= 16} onClick={() => set('filter', [...rows, { key: '', value: '' }])}>Add filter row</button>
        <span className="admin-field-hint">Every row must equal the payload field; a dot reaches a nested field. At most 16 rows.</span>
      </fieldset>
      <NumberField label="Debounce (seconds)" value={form.debounceSecs} placeholder="0" onChange={(v) => set('debounceSecs', v)}
        hint="Wait until no such event came for this long, then run once with the last one. 0: run for each event." />
      <NumberField label="Max wait (seconds)" value={form.maxWaitSecs} placeholder="10 × debounce" onChange={(v) => set('maxWaitSecs', v)}
        hint="The longest a steady stream of events waits before it runs." />
      <NumberField label="Cooldown (seconds)" value={form.cooldownSecs} placeholder="0" onChange={(v) => set('cooldownSecs', v)}
        hint="After a started run, ignore events for this long." />
      <NumberField label="Max depth" value={form.maxDepth} placeholder="3" onChange={(v) => set('maxDepth', v)}
        hint="Ignore events this many hops or more from their first cause (1 to 10)." />
      <NumberField label="Max age (seconds)" value={form.maxAgeSecs} placeholder="3600" onChange={(v) => set('maxAgeSecs', v)}
        hint="An event older than this when ax handles it is not acted on." />
      <label className="admin-field orch-check"><input type="checkbox" checked={form.allowSelf} onChange={(e) => set('allowSelf', e.target.checked)} />
        <span>{form.target === 'workflow' ? "Let events caused by the workflow's own agents start it again" : 'Let events caused by its own agent start it again'}</span>
      </label>
    </>
  );
}

/** Fields every kind has: a run limit, the window, the priority; and those of a chosen policy. */
function CommonFields({ form, set }: { form: ScheduleForm; set: SetField }) {
  const event = form.kind === 'event';
  return (
    <>
      <NumberField label="Runs per hour" value={form.maxRunsPerHour} placeholder={event ? '12 (the default for events)' : 'no limit'} onChange={(v) => set('maxRunsPerHour', v)}
        hint={event ? 'At most this many runs in one hour. Empty: 12.' : 'At most this many runs in one hour. Empty: no limit.'} />
      {form.overlap === 'parallel' && <NumberField label="At the same time" value={form.maxConcurrent} placeholder="1" onChange={(v) => set('maxConcurrent', v)} hint="The most runs of this schedule at once (1 to 100)." />}
      {form.missed === 'catchUp' && <NumberField label="Catch-up limit" value={form.catchUpLimit} placeholder="3" onChange={(v) => set('catchUpLimit', v)} hint="The most missed times one catch-up runs (0 to 50)." />}
      <label className="admin-field"><span className="admin-field-label">Starts at</span><input className="settings-input" type="datetime-local" value={form.startAt} onChange={(e) => set('startAt', e.target.value)} /><span className="admin-field-hint">It fires only from this time, on the clock of {form.timezone}. Empty: from now.</span></label>
      <label className="admin-field"><span className="admin-field-label">Ends at</span><input className="settings-input" type="datetime-local" value={form.endAt} onChange={(e) => set('endAt', e.target.value)} /><span className="admin-field-hint">It fires only until this time. Empty: no end.</span></label>
      <NumberField label="Priority" value={form.priority} placeholder="0" onChange={(v) => set('priority', v)} hint="A higher number is started first when runs wait." />
    </>
  );
}

function ScheduleFields({ edit, form, setForm, agents, targets, editId, storedZone, preview: held, setPreview, call, sendBody, save, busy, onClose, bare, off, notice, refusalPanel, compare, onChange }: {
  form: ScheduleForm;
  setForm: (update: (old: ScheduleForm | null) => ScheduleForm | null) => void;
  agents: readonly string[];
  /** The target choice (SPEC-10 U2): the stored workflows (null until read) and why they could not be read; null: an agent only. */
  targets: { workflows: readonly WorkflowChoice[] | null; failed: string | null } | null;
  editId: string | null;
  /** The opened schedule's stored zone: kept in the timezone list when the browser does not list it (review 09-4). */
  storedZone: string;
  /** The last Check and preview answer, with the form it was asked for; only the form's own counts. */
  preview: HeldSchedulePreview | null;
  setPreview: (preview: HeldSchedulePreview | null) => void;
  call: (args: Fields) => Promise<Fields>;
  /** The body Save sends for a form; Check and preview sends the same. */
  sendBody: (form: ScheduleForm) => Record<string, unknown>;
  /** The stored schedule an edit starts from, so the window check reads the times Save sends (review 09-15). */
  edit: { stored: unknown } | null;
  save: () => void;
  busy: boolean;
  onClose: () => void;
  /** Without the card: a dialog around it holds the title and the description. */
  bare: boolean;
  off: boolean;
  notice: ReactNode;
  refusalPanel: ReactNode;
  compare: ReactNode;
  onChange: () => void;
}) {
  const checking = useOnce();
  const set = <K extends keyof ScheduleForm>(key: K, value: ScheduleForm[K]) => { setForm((old) => (old ? { ...old, [key]: value } : old)); setPreview(null); onChange(); };
  const problems = scheduleProblems(form, edit);
  // Review 09-1 finding 8: an answer is kept with the form it was asked for. An edit while the check is
  // out makes its late answer one for another form, so it shows nothing and does not enable Save.
  const preview = currentPreview(held, form);
  const check = () => checking.run(async () => {
    const key = previewKeyOf(form);
    try {
      const answer = await call({ action: 'schedulePreview', body: sendBody(form) });
      setPreview({ key, times: Array.isArray(answer.times) ? answer.times.filter((t): t is number => typeof t === 'number') : [], error: null });
    } catch (e) {
      setPreview({ key, times: [], error: e instanceof Error ? e.message : 'The schedule was refused' });
    }
  });
  const body = (
    <>
      <div className="admin-form orch-form">
        <label className="admin-field"><span className="admin-field-label">Id</span><input className="settings-input" value={form.id} disabled={editId !== null} onChange={(e) => set('id', e.target.value)} placeholder="nightly-review" /></label>
        {targets && (
          <div className="admin-field"><span className="admin-field-label">Starts</span>
            {/* A stored schedule keeps what it starts: the edit form lists only its own agent. */}
            <Segmented label="Starts" value={form.target} options={['agent', 'workflow'] as const} render={(t) => (t === 'agent' ? 'Agent' : 'Workflow')}
              disabled={editId !== null} onChange={(target) => set('target', target)} />
            <span className="admin-field-hint">{editId !== null ? 'A stored schedule keeps what it starts. Make a new schedule to start something else.' : 'An agent run, or a run of a stored workflow.'}</span>
          </div>
        )}
        {form.target === 'workflow' ? (
          <label className="admin-field"><span className="admin-field-label">Workflow</span>
            <select className="settings-input" value={form.workflow} onChange={(e) => set('workflow', e.target.value)}>
              {!form.workflow && <option value="">{targets?.workflows === null ? (targets.failed ? 'The workflows could not be read' : 'Reading the workflows…') : 'Choose a workflow'}</option>}
              {(() => {
                // A stored schedule keeps what it starts (review 10-R11 A3): an edit offers only its own
                // workflow, as an agent schedule's edit offers only its own agent.
                if (editId !== null) return form.workflow ? <option value={form.workflow}>{targets?.workflows?.find((w) => w.id === form.workflow)?.label ?? form.workflow}</option> : null;
                const known = targets?.workflows ?? [];
                const shown = form.workflow && !known.some((w) => w.id === form.workflow) ? [{ id: form.workflow, label: form.workflow }, ...known] : known;
                return shown.map((w) => <option key={w.id} value={w.id}>{w.label}</option>);
              })()}
            </select>
            {targets?.workflows?.length === 0 && <span className="admin-field-hint">No workflow is stored yet. Make one on the Workflows page.</span>}
          </label>
        ) : (
          <label className="admin-field"><span className="admin-field-label">Agent</span>
            <select className="settings-input" value={form.agent} onChange={(e) => set('agent', e.target.value)}>{/* The select shows what the form holds: no agent yet is an option of its own, so a later list can be chosen from. */}
              {!form.agent && <option value="">Choose an agent</option>}
              {(form.agent && !agents.includes(form.agent) ? [form.agent, ...agents] : agents).map((agent) => <option key={agent}>{agent}</option>)}</select>
          </label>
        )}
        <div className="admin-field form-field--wide"><span className="admin-field-label">Fires</span>
          <Segmented label="Trigger" value={form.kind} options={['cron', 'interval', 'once', 'event', 'startup', 'manual'] as const} onChange={(kind) => set('kind', kind)} />
        </div>
        {form.kind === 'cron' && (
          <>
            <label className="admin-field"><span className="admin-field-label">Cron expression</span>
              <input className="settings-input mono" value={form.expression} onChange={(e) => set('expression', e.target.value)} />
              <span className="admin-field-hint">{describeCron(form.expression)}</span>
            </label>
            <div className="orch-facts form-presets" role="group" aria-label="Common schedules">
              {CRON_PRESETS.map((preset) => <button key={preset.expression} type="button" className="btn btn-subtle btn-sm" onClick={() => set('expression', preset.expression)}>{preset.label}</button>)}
            </div>
          </>
        )}
        {form.kind === 'interval' && <label className="admin-field"><span className="admin-field-label">Every (minutes)</span><input className="settings-input" type="number" min={1} value={form.everyMinutes} onChange={(e) => set('everyMinutes', Number(e.target.value))} /></label>}
        {form.kind === 'once' && <label className="admin-field"><span className="admin-field-label">At</span><input className="settings-input" type="datetime-local" value={form.at} onChange={(e) => set('at', e.target.value)} /><span className="admin-field-hint">On the clock of the timezone below ({form.timezone}).</span></label>}
        {form.kind === 'event' && <EventFields form={form} set={set} />}
        <label className="admin-field"><span className="admin-field-label">Timezone</span>
          <select className="settings-input" value={form.timezone} onChange={(e) => set('timezone', e.target.value)}>{zoneOptions(ZONES, form.timezone, storedZone).map((zone) => <option key={zone}>{zone}</option>)}</select>
        </label>
        <label className="admin-field"><span className="admin-field-label">While the previous run is going</span>
          <select className="settings-input" value={form.overlap} onChange={(e) => set('overlap', e.target.value)}><option value="skip">skip this one</option><option value="queue">queue it</option><option value="replace">replace the previous run</option><option value="parallel">run in parallel</option></select>
        </label>
        <label className="admin-field"><span className="admin-field-label">After the scheduler was down</span>
          <select className="settings-input" value={form.missed} onChange={(e) => set('missed', e.target.value)}><option value="skip">skip what was missed</option><option value="runOnce">run once</option><option value="catchUp">catch up (bounded)</option><option value="reschedule">start again from now</option></select>
        </label>
        <CommonFields form={form} set={set} />
        {form.target === 'workflow' ? (
          <label className="admin-field"><span className="admin-field-label">Input</span><textarea className="drawer-textarea" value={form.prompt} onChange={(e) => set('prompt', e.target.value)} />
            <span className="admin-field-hint">Given to the workflow's nodes as {'{{input}}'}. An event adds its payload, fenced. A workflow input that is required and has no default cannot be given here: Check and preview says so, and Save stays held.</span>
          </label>
        ) : <label className="admin-field"><span className="admin-field-label">Prompt</span><textarea className="drawer-textarea" value={form.prompt} onChange={(e) => set('prompt', e.target.value)} /></label>}
      </div>
      {/* fixed-list: the problems of the form being filled in */}
      {problems.length > 0 && <ul className="form-problems">{problems.map((problem) => <li key={problem}>{problem}</li>)}</ul>}
      {notice}
      <div className="form-actions">
        <button type="button" className="btn btn-secondary" disabled={problems.length > 0 || checking.busy} aria-busy={checking.busy} onClick={() => void check()}>{checking.busy ? 'Checking…' : 'Check and preview'}</button>
        <span className="form-actions-gap" />
        {/* In a dialog its head has Close: this one backs out of the form, and waits while Save is in flight. */}
        <button type="button" className="btn btn-secondary" onClick={onClose} disabled={bare && busy}>{bare ? 'Cancel' : 'Close'}</button>
        <button type="button" className="btn" disabled={off || problems.length > 0 || preview === null || preview.error !== null || busy} aria-busy={busy} onClick={save}>{busy ? 'Saving…' : 'Save'}</button>
      </div>
      {refusalPanel}
      {compare}
      {preview?.error && <p className="hint" role="alert">{preview.error}</p>}
      {preview && !preview.error && (
        <section aria-label="Preview">
          <h3>Next ten</h3>
          {preview.times.length === 0 ? <p className="hint">{noFireTimeText(form.kind, form.endAt.trim() ? zonedToUtc(form.endAt, form.timezone) : null)}</p> : (
            <>
              <ol className="orch-times">{previewTimesOf(preview.times.slice(0, 10), form.timezone).map((time) => <FireTime key={time.at} at={time.at} local={time.local} />)}</ol>
              <h3>Calendar</h3>
              <p className="hint">{CALENDAR_HINT(form.timezone)}</p>
              {/* fixed-list: the times of one day in the preview */}
              {/* fixed-list: the days of the schedule preview */}
              <ul className="orch-calendar">{calendar(preview.times, form.timezone).map((day) => (
                <li key={day.key}><strong>{day.day}</strong><span>{day.times.map((time, i) => <span key={time.at}>{i > 0 && ', '}{time.yours}{time.wall && <> <span className="mono">({time.wall})</span></>}{time.dst && <> <span className="orch-dst"><Badge icon="warning" label={time.dst} tone="warn" /></span></>}</span>)}</span></li>
              ))}</ul>
            </>
          )}
        </section>
      )}
    </>
  );
  if (bare) return body;
  return (
    <PageCard title={scheduleTitle(editId)} description={scheduleDescription(editId)}>
      {body}
    </PageCard>
  );
}

const TRIGGER_ICONS: Readonly<Record<string, string>> = { cron: 'calendar', interval: 'history', once: 'calendar', event: 'zap', startup: 'play', manual: 'play' };

/**
 * The schedules and events that start a stored workflow (SPEC-10 U2: trigger badges): each with its
 * kind, its trigger in words and its status as the Schedules page says it (review 10-R8 F2): paused,
 * not running, Not firing or finished with why, active only when it fires. A failed read is said as
 * such, never as "no triggers"; a refresh that fails keeps the last list and says it is the last one read.
 */
export function WorkflowTriggers({ id }: { id: string }) {
  // Read afresh when a workflow opens: a list read earlier may predate a schedule made since.
  const query = useQuery(TOOL, { action: 'schedules' }, { maxAgeMs: 0, refreshMs: 15_000 });
  // The kill switch and the host, as the Schedules page reads them; without them nothing reads "active".
  const overview = useQuery(TOOL, { action: 'overview' }, { refreshMs: 15_000 });
  const ctx = scheduleContextOf(overview.result && !overview.result.isError ? overview.result.structuredContent : null);
  const good = useRef<unknown>(null);
  good.current = keptRead(good.current, query.result);
  const failed = failureOf(query);
  const title = `Started by`;
  if (good.current === null) {
    return (
      <section className="wf-triggers" aria-label={`What starts ${id}`}>
        <h3 className="wf-panel-title">{title}</h3>
        {failed ? <ErrorState title={`The schedules could not be read, so what starts ${id} is not known`} message={failed} onRetry={query.refetch} />
          : <p className="hint">Reading the schedules…</p>}
      </section>
    );
  }
  const triggers = workflowTriggers(good.current, id, ctx);
  return (
    <section className="wf-triggers" aria-label={`What starts ${id}`}>
      <h3 className="wf-panel-title">{title}</h3>
      {failed && <p className="orch-degraded" role="alert">The schedules could not be read again: {failed.replace(/[.\s]+$/, '')}. This is the last list read.</p>}
      {triggers.length === 0 ? <p className="hint">No schedule or event starts this workflow. Make one on the Schedules page and choose Workflow under Starts.</p> : (
        <VirtualItems items={triggers} what="triggers">{(shown) => (<ul className="wf-trigger-list">
          {shown.map((t) => (
            <li key={t.id} className="wf-trigger" data-trigger={t.id}>
              <Badge icon={TRIGGER_ICONS[t.kind] ?? 'symbol-misc'} label={t.kind} tone={t.kind === 'event' ? 'info' : undefined} />
              <span className="mono">{t.id}</span>
              <span className="hint">{t.description}</span>
              <Badge icon={scheduleStatusBadge(t.status).icon} label={t.status} tone={scheduleStatusBadge(t.status).tone} />
              {t.sentences.map((sentence) => <span key={sentence} className="hint wf-trigger-why" data-field="trigger-why">{sentence}</span>)}
            </li>
          ))}
        </ul>)}</VirtualItems>
      )}
    </section>
  );
}

const scheduleTitle = (editId: string | null) => (editId ? `Edit ${editId}` : 'New schedule');
const scheduleDescription = (editId: string | null) => (editId ? 'Saving stores a new version. Fields this form does not show stay as they are.' : 'A schedule is stored paused. Resume it when it is right.');

/**
 * The schedule editor in a dialog of its own, over another editor (review 08-5): while it is
 * open nothing under it can drop its form. Closing it with changes asks first; while its save
 * is in flight it does not close. On close the focus goes back to what opened it.
 */
export function ScheduleDialog({ agents, editId = null, onClose, workflowTarget = false, agentsFailed = null }: {
  agents: readonly string[]; editId?: string | null; onClose: () => void; workflowTarget?: boolean; agentsFailed?: string | null;
}) {
  const [state, setState] = useState<ScheduleFormState>({ changed: false, busy: false });
  const [asking, setAsking] = useState(false);
  const requestClose = () => {
    if (state.busy) return;
    if (state.changed) setAsking(true); else onClose();
  };
  // Closing the tab or reloading with a form that is not saved warns, as the agent editor does (review 08-6).
  useEffect(() => {
    if (!state.changed) return;
    const warn = (e: BeforeUnloadEvent) => e.preventDefault();
    window.addEventListener('beforeunload', warn);
    return () => window.removeEventListener('beforeunload', warn);
  }, [state.changed]);
  return (
    // A blade (edit and create open beside the list); its own question guards the close, so the blade's is off.
    <Blade title={scheduleTitle(editId)} subtitle={scheduleDescription(editId)} width="lg" onClose={requestClose} testId="schedule-blade">
      <div className="dialog-pad"><ScheduleEditor agents={agents} editId={editId} bare workflowTarget={workflowTarget} agentsFailed={agentsFailed} onClose={onClose} onCancel={requestClose} onState={setState} /></div>
      {asking && (
        <ConfirmDialog
          title="Discard the schedule changes?"
          message={`The changes to ${editId ?? 'the new schedule'} are not saved. Discarding them closes the schedule form; the stored schedules stay as they are.`}
          confirmLabel="Discard"
          cancelLabel="Keep editing"
          onCancel={() => setAsking(false)}
          onConfirm={() => { setAsking(false); onClose(); }}
        />
      )}
    </Blade>
  );
}

const NEW_WORKFLOW: WorkflowDoc = { id: 'new-workflow', name: 'New workflow', nodes: [] };

/** Said while a workflow save is on its way: nothing closes, opens or changes the designer until it answers (review 10-R4 A1, A2). */
export const SAVE_WAIT = 'Saving the workflow: Close, Edit and New workflow wait for the save to finish.';

/**
 * A workflow in the designer (SPEC-10 U1, U4): the canvas and its panel, and
 * beside them the canonical source as JSON or YAML. Each follows the other;
 * a source that does not read keeps the canvas on the last one that did.
 * A stored workflow opens as `workflowShow` reads it: `unknownKeys` are the
 * keys of the stored body this ax does not know. They are left out of the
 * definition, so they are named here and Save asks before it stores the
 * workflow without them. Reload after a conflict reads the stored version
 * with `workflowShow` too: Take and Keep make its version and its unknown
 * keys the ones the next save starts from (review 10-R2 A1).
 *
 * `onClose` is called after a save; Close calls `onCancel`, which asks first
 * while the canvas has unsaved changes (`onDirty` says when; review 10-R2 A2).
 * While a save is on its way (`onBusy` says when) the canvas, its panel, the
 * source and Check are locked and Close waits: what is stored is what was
 * shown when Save was pressed (review 10-R4 A2). A Check answer is used only
 * for the canvas it checked: an edit, Take or a newer check makes it stale,
 * and the check of a refused save is never held back by one on its way
 * (review 10-R4 A3).
 */
export function WorkflowEditor({ source: initial, version = null, unknownKeys: openedKeys = [], onClose, onCancel, onDirty, onBusy }: {
  source: string | null; version?: number | null; unknownKeys?: readonly Problem[]; onClose: () => void;
  onCancel?: (() => void) | undefined; onDirty?: ((dirty: boolean) => void) | undefined; onBusy?: ((busy: boolean) => void) | undefined;
}) {
  const [format, setFormat] = useState<SourceFormat>('json');
  const [doc, setDoc] = useState<WorkflowDoc>(() => (initial === null ? NEW_WORKFLOW : fromSource(initial, 'json').value ?? NEW_WORKFLOW));
  // What the canvas started from (or took since): a change from it is not saved yet.
  const [savedDoc, setSavedDoc] = useState<WorkflowDoc>(doc);
  const [unknownKeys, setUnknownKeys] = useState<readonly Problem[]>(openedKeys);
  const [text, setText] = useState(() => (initial === null ? toSource(NEW_WORKFLOW, 'json') : (fromSource(initial, 'json').value ? toSource(fromSource(initial, 'json').value!, 'json') : initial)));
  const [textError, setTextError] = useState<string | null>(() => (initial === null ? null : fromSource(initial, 'json').error));
  const [verdict, setVerdict] = useState<string | null>(null);
  const [problems, setProblems] = useState<Problem[]>([]);
  const [base, setBase] = useState<number | null>(version);
  const [pending, setPending] = useState<string | null>(null);
  const [askDrop, setAskDrop] = useState(false);
  const call = useCall();
  const editing = initial !== null;
  const editId = editing ? String(fields(fromSource(initial, 'json').value).id ?? '') : null;
  const checking = useLatest();
  const checks = checking.latest;
  const check = useCallback(async (body: WorkflowDoc, after: 'check' | 'save') => {
    const mine = checks.begin();
    try {
      const answer = await call({ action: 'workflowValidate', body });
      if (!checks.current(mine)) return;
      const found = problemsOf(answer);
      setProblems(found);
      if (answer.valid === false) setVerdict(`Not valid: ${found.length === 1 ? '1 problem' : `${found.length} problems`}, each shown on its node or connection and listed below the canvas.`);
      else if (after === 'check') setVerdict(`Valid. Order: ${Array.isArray(answer.order) ? answer.order.join(', ') : ''}`);
    } catch (e) {
      if (!checks.current(mine)) return;
      setVerdict(e instanceof Error ? e.message : 'The workflow was refused');
    } finally {
      checks.end(mine);
    }
  }, [call, checks]);
  const { save, busy, refusal, clearRefusal } = useSave(onClose, { inline: true });
  // A save the server refused for its content: the problems go on the canvas too.
  useEffect(() => { if (refusal?.kind === 'other') void check(doc, 'save'); }, [refusal]);
  // It refreshes on its own, so it sees the module go off elsewhere; a new workflow reads it for that too.
  const list = useQuery(TOOL, { action: 'workflows' }, { refreshMs: 10_000 });
  const good = useRef<unknown>(null);
  good.current = keptRead(good.current, list.result);
  const off = readSaysOff(good.current);
  const failed = editing || good.current !== null ? failureOf(list) : null;
  // The stored version as workflowShow reads it after Reload: the list leaves its unknown keys out.
  const [storedNow, setStoredNow] = useState<ShownWorkflow | null>(null);
  const [reloadFailed, setReloadFailed] = useState<string | null>(null);
  const reloading = useOnce();
  const reload = () => void reloading.run(async () => {
    setReloadFailed(null);
    try {
      const shown = shownWorkflow(await call({ action: 'workflowShow', id: editId }));
      if (shown) setStoredNow(shown); else setReloadFailed('the answer held no workflow');
    } catch (e) {
      setReloadFailed(e instanceof Error ? e.message : 'the read was refused');
    }
  });
  const changed = () => { checks.drop(); setVerdict(null); clearRefusal(); };
  const fromCanvas = (next: WorkflowDoc) => { setDoc(next); setText(toSource(next, format)); setTextError(null); changed(); };
  const fromText = (next: string) => {
    setText(next);
    const read = fromSource(next, format);
    setTextError(read.error);
    if (read.value) setDoc(read.value);
    changed();
  };
  const switchFormat = (next: SourceFormat) => {
    if (next === format || textError || busy) return;
    setFormat(next);
    setText(toSource(doc, next));
  };
  const take = (value: unknown) => {
    checks.drop();
    const next = fields(value);
    setDoc(next);
    setText(toSource(next, format));
    setTextError(null);
  };
  const ready = textError === null;
  const dirty = textError !== null || pending !== null || JSON.stringify(canonical(doc)) !== JSON.stringify(canonical(savedDoc));
  useEffect(() => { onDirty?.(dirty); }, [dirty, onDirty]);
  useEffect(() => () => onDirty?.(false), [onDirty]);
  useEffect(() => { onBusy?.(busy); }, [busy, onBusy]);
  useEffect(() => () => onBusy?.(false), [onBusy]);
  // Closing the tab or reloading with a canvas that is not saved warns, as the schedule form does (review 08-6).
  useEffect(() => {
    if (!dirty) return;
    const warn = (e: BeforeUnloadEvent) => e.preventDefault();
    window.addEventListener('beforeunload', warn);
    return () => window.removeEventListener('beforeunload', warn);
  }, [dirty]);
  // An edit stores the workflow it opened: a changed id (typed in the source) holds Save with its reason,
  // and the save names the stored id, so the server refuses another one too (review round 5, A1).
  const idProblem = workflowIdProblem(editId, doc.id);
  const store = () => void save(workflowSaveArgs(canonical(doc), editId, base), 'The workflow was stored as a new version.');
  const keysText = unknownKeys.map((p) => p.field || p.message).join(', ');
  return (
    // A blade over the list (edit and create open in blades). The page asks before unsaved changes go, so the
    // blade's own question is off; while a save is on its way its Close waits (review 10-R4 A1).
    <Blade title={editId ? `Workflow ${editId}` : 'New workflow'} width="lg" busy={busy} onClose={onCancel ?? onClose} testId="workflow-blade"
      subtitle="Add nodes from the palette, connect them, and configure the selected one. Nodes with the same needs run in parallel; an approval node waits for a person."
      footer={(
        <div className="blade-foot blade-foot--notes">
          {/* What holds Save is said right above it, in the footer the person looks at before saving. */}
          {(off || busy || pending || idProblem) && (
            <div className="blade-foot-notes">
              {off && <OffNote stale={failed !== null} />}
              {busy && <p className="hint" role="status">{SAVE_WAIT}</p>}
              {pending && <p className="hint" role="status">{pending}</p>}
              {idProblem && <p className="hint" role="status">{idProblem}</p>}
            </div>
          )}
          <span className="form-actions-gap" />
          <button type="button" className="btn btn-secondary" disabled={!ready || busy || checking.busy} aria-busy={checking.busy} onClick={() => void check(doc, 'check')}>{checking.busy ? 'Checking…' : 'Check'}</button>
          <button type="button" className="btn" disabled={off || !ready || busy || pending !== null || idProblem !== null || (editing && base === null)} aria-busy={busy}
            onClick={() => (unknownKeys.length > 0 ? setAskDrop(true) : store())}>{busy ? 'Saving…' : 'Save'}</button>
        </div>
      )}>
      <div className="dialog-pad wf-editor-body">
      {unknownKeys.length > 0 && (
        <section className="wf-unknown" aria-label="Keys ax does not know">
          <p><Badge icon="warning" label="Keys ax does not know" tone="warn" /> The stored version has keys this ax does not know. They are left out of the canvas and the source below. Saving stores the workflow without them; Save asks first. To keep them, close without saving and use the ax version that wrote them.</p>
          {/* fixed-list: the problems of one stored version */}
          <ul className="hint">{unknownKeys.map((p, i) => <li key={`${i}-${p.message}`}>{problemText(p)}</li>)}</ul>
        </section>
      )}
      <WorkflowDesigner doc={doc} onChange={fromCanvas} problems={problems} disabled={!ready || busy} onDraftProblem={setPending} storedId={editId}
        triggers={editing && editId ? <WorkflowTriggers id={editId} /> : null}
        disabledReason={busy ? 'Saving… The canvas, its panel and the source can be changed again once the save has answered.'
          : ready ? undefined : 'The source does not read, so the canvas shows the last version that did and cannot be edited. Fix the source to go on.'} />
      <div className="wf-source">
        <div className="wf-source-head">
          <Segmented label="Source format" value={format} options={['json', 'yaml'] as const} render={(f) => (f === 'json' ? 'JSON' : 'YAML')} onChange={switchFormat} disabled={busy} />
          <span className="hint">The canonical form: comments and key order are not kept.{textError ? ' Fix the source before switching the format.' : ''}</span>
        </div>
        <label className="admin-field">
          <span className="admin-field-label">Source</span>
          <textarea className="drawer-textarea orch-source" spellCheck={false} value={text} disabled={busy} onChange={(e) => fromText(e.target.value)} aria-invalid={textError !== null} />
          <span className="admin-field-hint">{textError ?? `${designNodes(doc).length} nodes, ${designEdges(doc).length} connections.`}</span>
        </label>
      </div>
      {verdict && <p className="hint" role="status">{verdict}</p>}
      {failed && <ReadFailed what={editId || 'The workflows'} failed={failed} />}
      {reloadFailed && <ReadFailed what={editId || 'The workflow'} failed={reloadFailed} />}
      <OtherRefusal refusal={refusal} what="workflow" advice="The draft is kept. The problems are shown on their nodes and connections and listed below the canvas." />
      {askDrop && (
        <ConfirmDialog title="Save without the unknown keys?"
          message={`The stored version has keys this ax does not know: ${keysText}. The new version is stored without them, and they are gone from then on.`}
          confirmLabel="Save without them" cancelLabel="Keep editing" busy={busy}
          onCancel={() => setAskDrop(false)} onConfirm={() => { setAskDrop(false); store(); }} />
      )}
      <RefusalPanel refusal={refusal} reloading={reloading.busy} onReload={editing ? reload : undefined} />
      {storedNow && (
        <CompareStored version={storedNow.version} stored={JSON.stringify(storedNow.doc, null, 2)} disabled={busy}
          note={storedNow.unknownKeys.length > 0 && <p className="hint">It also has keys this ax does not know: {storedNow.unknownKeys.map((p) => p.field || p.message).join(', ')}. A save from here leaves them out; Save asks first.</p>}
          onTake={() => { take(storedNow.doc); setSavedDoc(storedNow.doc); setBase(storedNow.version); setUnknownKeys(storedNow.unknownKeys); setStoredNow(null); clearRefusal(); }}
          onKeep={() => { setBase(storedNow.version); setUnknownKeys(storedNow.unknownKeys); setStoredNow(null); clearRefusal(); }} />
      )}
      </div>
    </Blade>
  );
}
