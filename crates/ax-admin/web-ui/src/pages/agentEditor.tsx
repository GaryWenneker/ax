// The structured agent editor (agent-orchestration-overhaul SPEC-08 U1, U6, U8):
// one editor for a project agent, in sections, with a source mode over the same
// draft. It saves through `ax_policy_manage`, the one write path, which works
// with the module off and keeps unknown frontmatter keys.
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import Markdown from '../components/Markdown';
import { QueryView } from '../components/QueryView';
import {
  LIST_MODE_FIELDS, SECTIONS, draftFrom, fallbacksText, fallbacksValue, draftSaveArgs, fromSource, getPath, listText, listValue, networkForm, networkValue, newAgentDraft, numberField,
  setPath, toSource, unknownKeys, renameProblem, draftChanged, withMachineCap, holdNumber, heldStill, numberText, type Draft, type HeldNumber, type NetworkMode, type SectionId, type SourceFormat,
} from '../agentDraft';
import { agentSchedules, previewArgs, readinessFrom, schedulingState } from '../agentEditorModel';
import { restoreArgs, revisionsFrom } from '../agentTemplatesModel';
import ConfirmDialog from '../components/ConfirmDialog';
import { orchestrationOn } from '../modulesModel';
import { ContextPicker, ControlsTable, PreviewView, VendorChoice, type PreviewState } from './agentEditorParts';
import { useTruthfulSchedules } from './orchestration';
import { ScheduleDialog } from './orchestrationEditors';
import { NextFire, ScheduleStatus, SCHEDULE_REFRESH_MS } from './orchestrationScheduling';
import { saveRefusal } from '../orchestrationModel';
import { useQuery } from '../store/hooks';
import { useOnce } from '../useOnce';
import { Segmented, Switch } from '../ui/Controls';
import Dialog from '../ui/Dialog';
import { Skeleton } from '../ui/Layout';
import { failureOf } from '../viewState';
import Code from '../components/Code';

type Answer = { structuredContent: unknown };
type Refusal = ReturnType<typeof saveRefusal>;

/** Calls `ax_policy_manage` for agents; a refusal is thrown with the server's words. */
function useManage() {
  const connection = useActiveConnection();
  return useCallback(async (args: Record<string, unknown>): Promise<Answer> => {
    const result = await callTool(connection.id, 'ax_policy_manage', { kind: 'agent', ...args });
    if (result.isError) throw new Error(result.text || 'The environment refused the change');
    return result;
  }, [connection.id]);
}

interface FieldProps {
  draft: Draft;
  path: string;
  label: string;
  hint?: string;
  onChange: (path: string, value: unknown) => void;
  disabled?: boolean;
}

const fieldId = (path: string) => `agent-${path.replace(/\./g, '-')}`;

function Field({ id, label, hint, error, wide, children }: { id: string; label: string; hint?: string | undefined; error?: string | null | undefined; wide?: boolean; children: ReactNode }) {
  return (
    <div className={`admin-field${wide ? ' drawer-wide' : ''}`}>
      <label htmlFor={id}>{label}{hint && <span className="admin-field-hint"> ({hint})</span>}</label>
      {children}
      {error && <span className="admin-field-hint agent-field-error" id={`${id}-error`} role="alert">{error}</span>}
    </div>
  );
}

function TextField({ draft, path, label, hint, onChange, disabled, mono, wide }: FieldProps & { mono?: boolean; wide?: boolean }) {
  const value = getPath(draft.frontmatter, path);
  const id = fieldId(path);
  return (
    <Field id={id} label={label} hint={hint} wide={wide ?? false}>
      <input id={id} className={`settings-input${mono ? ' settings-input--mono' : ''}`} disabled={disabled} value={typeof value === 'string' ? value : value === undefined ? '' : String(value)} onChange={(e) => onChange(path, e.target.value)} />
    </Field>
  );
}

function ListField({ draft, path, label, hint, onChange, disabled }: FieldProps) {
  const stored = listText(getPath(draft.frontmatter, path));
  // The text is kept while typing ("a, "), and written as a list.
  const [text, setText] = useState(stored);
  const [seen, setSeen] = useState(stored);
  if (stored !== seen && listText(listValue(text)) !== stored) {
    setSeen(stored);
    setText(stored);
  }
  const id = fieldId(path);
  return (
    <Field id={id} label={label} hint={hint ?? 'comma-separated'}>
      <input id={id} className="settings-input settings-input--mono" disabled={disabled} value={text} onChange={(e) => { setText(e.target.value); setSeen(listText(listValue(e.target.value))); onChange(path, listValue(e.target.value)); }} />
    </Field>
  );
}

/** Fallback vendors, tried in order when the first cannot run: `vendor` or `vendor:model`. */
function FallbacksField({ draft, onChange }: { draft: Draft; onChange: (path: string, value: unknown) => void }) {
  const stored = fallbacksText(getPath(draft.frontmatter, 'fallbacks'));
  const [text, setText] = useState(stored);
  const [seen, setSeen] = useState(stored);
  if (stored !== seen && fallbacksText(fallbacksValue(text)) !== stored) {
    setSeen(stored);
    setText(stored);
  }
  return (
    <Field id="agent-fallbacks" label="Fallbacks" hint="vendor or vendor:model, comma-separated" wide>
      <input id="agent-fallbacks" className="settings-input settings-input--mono" value={text} onChange={(e) => { setText(e.target.value); setSeen(fallbacksText(fallbacksValue(e.target.value))); onChange('fallbacks', fallbacksValue(e.target.value)); }} />
    </Field>
  );
}

/**
 * A number field. Text that does not read is held by the editor with its problem,
 * so it survives a section switch or source mode, and blocks Save until it is
 * fixed or the stored value under it is replaced (review 08-3).
 */
function NumberInput({ draft, path, label, hint, onChange, disabled, rule, held, onHold }: FieldProps & {
  rule: { integer?: boolean; min?: number };
  /** The text this field held when it was last shown, if it did not read. */
  held: HeldNumber | undefined;
  onHold: (path: string, entry: HeldNumber | null) => void;
}) {
  const storedText = numberText(getPath(draft.frontmatter, path));
  // Held text counts only over the value it was typed over; a replaced value shows as stored.
  const [text, setText] = useState(held && held.over === storedText ? held.text : storedText);
  const [seen, setSeen] = useState(storedText);
  if (storedText !== seen) {
    setSeen(storedText);
    setText(storedText);
  }
  const read = numberField(text, rule);
  const id = fieldId(path);
  return (
    <Field id={id} label={label} hint={hint ?? 'empty: inherited or no limit'} error={read.error}>
      <input id={id} className="settings-input num" inputMode="decimal" disabled={disabled} value={text} aria-invalid={read.error !== null} aria-describedby={read.error ? `${id}-error` : undefined}
        onChange={(e) => {
          const next = numberField(e.target.value, rule);
          setText(e.target.value);
          if (next.error === null) {
            onHold(path, null);
            setSeen(numberText(next.value));
            onChange(path, next.value);
          } else {
            onHold(path, { text: e.target.value, error: next.error, over: storedText });
          }
        }} />
    </Field>
  );
}

/** A choice where an unset value inherits from the parent agent. */
function ChoiceField({ draft, path, label, hint, onChange, disabled, options, unset = 'Inherited' }: FieldProps & { options: readonly (readonly [string, string])[]; unset?: string }) {
  const value = getPath(draft.frontmatter, path);
  const id = fieldId(path);
  const current = value === undefined ? '' : String(value);
  return (
    <Field id={id} label={label} hint={hint}>
      <select id={id} className="settings-input" disabled={disabled} value={current} onChange={(e) => onChange(path, e.target.value === '' ? undefined : e.target.value)}>
        <option value="">{unset}</option>
        {options.map(([option, text]) => <option key={option} value={option}>{text}</option>)}
        {current !== '' && !options.some(([option]) => option === current) && <option value={current}>{current}</option>}
      </select>
    </Field>
  );
}

/** On, off or inherited. */
function FlagField(props: FieldProps) {
  const value = getPath(props.draft.frontmatter, props.path);
  const id = fieldId(props.path);
  return (
    <Field id={id} label={props.label} hint={props.hint}>
      <select id={id} className="settings-input" disabled={props.disabled} value={value === true ? 'on' : value === false ? 'off' : ''} onChange={(e) => props.onChange(props.path, e.target.value === '' ? undefined : e.target.value === 'on')}>
        <option value="">Inherited</option>
        <option value="on">On</option>
        <option value="off">Off</option>
      </select>
    </Field>
  );
}

function NetworkField({ draft, onChange, disabled }: { draft: Draft; onChange: (path: string, value: unknown) => void; disabled?: boolean }) {
  const form = networkForm(getPath(draft.frontmatter, 'permissions.network'));
  const set = (next: { mode: NetworkMode; hosts: string }) => onChange('permissions.network', networkValue(next));
  // The hosts are kept as typed ("a, "), as ListField keeps its text, and written as a list (review 08-2).
  const [text, setText] = useState(form.hosts);
  const [seen, setSeen] = useState(form.hosts);
  if (form.hosts !== seen && listText(listValue(text)) !== form.hosts) {
    setSeen(form.hosts);
    setText(form.hosts);
  }
  return (
    <>
      <Field id="agent-permissions-network" label="Network">
        <select id="agent-permissions-network" className="settings-input" disabled={disabled} value={form.mode === 'inherit' ? '' : form.mode} onChange={(e) => set({ mode: (e.target.value || 'inherit') as NetworkMode, hosts: text })}>
          <option value="">Inherited</option>
          <option value="none">None</option>
          <option value="allowlist">These hosts only</option>
          <option value="any">Any host</option>
        </select>
      </Field>
      {form.mode === 'allowlist' && (
        <Field id="agent-permissions-hosts" label="Hosts" hint="comma-separated">
          <input id="agent-permissions-hosts" className="settings-input settings-input--mono" disabled={disabled} value={text} onChange={(e) => { setText(e.target.value); setSeen(listText(listValue(e.target.value))); set({ mode: 'allowlist', hosts: e.target.value }); }} />
        </Field>
      )}
    </>
  );
}

function MemoryScopes({ draft, onChange, disabled }: { draft: Draft; onChange: (path: string, value: unknown) => void; disabled?: boolean }) {
  const scopes = getPath(draft.frontmatter, 'memory.scopes');
  const list = Array.isArray(scopes) ? scopes.map(String) : [];
  const toggle = (scope: string, on: boolean) => onChange('memory.scopes', on ? [...list.filter((s) => s !== scope), scope] : list.filter((s) => s !== scope));
  return (
    <fieldset className="admin-field agent-scopes">
      <legend>Memory read <span className="admin-field-hint">(none chosen: both)</span></legend>
      {(['project', 'global'] as const).map((scope) => (
        <label key={scope} className="toggle-line">
          <input type="checkbox" disabled={disabled} checked={list.includes(scope)} onChange={(e) => toggle(scope, e.target.checked)} /> {scope === 'project' ? 'This project' : 'The machine (global)'}
        </label>
      ))}
    </fieldset>
  );
}

/**
 * What one agent's schedules are; they are their own records (SPEC-08 C2). Edit and
 * Add schedule open the schedule editor of the Schedules pages in a dialog over this
 * editor (review 08-5): while it is open nothing here can drop its form, and it asks
 * before it discards its own changes. A save refreshes the list.
 */
function Scheduling({ name, tool, module }: { name: string | null; tool: boolean; module: boolean }) {
  const state = schedulingState({ name, tool, module });
  const query = useQuery('ax_orchestration', state === 'list' ? { action: 'schedules' } : null, { maxAgeMs: 20_000, refreshMs: SCHEDULE_REFRESH_MS });
  const [open, setOpen] = useState<{ editId: string | null } | null>(null);
  // An open schedule form stays, in the same place, whatever the section shows: switched off elsewhere, the form
  // says so itself, keeps its text and disables Save; it never unmounts without its question (review 08-6).
  return (
    <>
      <SchedulingBody name={name} state={state} query={query} onOpen={setOpen} />
      {open && name && <ScheduleDialog key={open.editId ?? 'new'} agents={open.editId ? [] : [name]} editId={open.editId} onClose={() => setOpen(null)} />}
    </>
  );
}

/** What the Scheduling section shows under an open schedule form: a hint, or the agent's schedules. */
function SchedulingBody({ name, state, query, onOpen }: { name: string | null; state: ReturnType<typeof schedulingState>; query: ReturnType<typeof useQuery>; onOpen: (open: { editId: string | null }) => void }) {
  if (!name || state === 'unsaved') return <p className="hint">Save the agent first; then add a schedule here or on its Schedules tab.</p>;
  if (state === 'off') return <p className="hint">Schedules belong to agent orchestration, which is off. Nothing runs.</p>;
  if (state === 'unavailable') return <p className="hint">The schedules are read through agent orchestration, which is not offered to this key.</p>;
  return (
    <div className="agent-scheduling">
      <QueryView query={query} what="the schedules" empty="" lines={3}>
        {(value) => <AgentScheduleList name={name} value={value} onOpen={onOpen} />}
      </QueryView>
      <div className="orch-facts"><button type="button" className="btn btn-subtle btn-sm" onClick={() => onOpen({ editId: null })}>Add schedule</button></div>
    </div>
  );
}

/**
 * The agent's schedules with the status the Schedules page shows, "Not firing" included, the
 * server's description and the next fire in your time and on the schedule's clock (SPEC-09 09-E, U4, U7).
 */
function AgentScheduleList({ name, value, onOpen }: { name: string; value: unknown; onOpen: (open: { editId: string | null }) => void }) {
  const truthful = useTruthfulSchedules();
  const read = agentSchedules(value, name);
  // An answer without a list is said, never shown as no schedules (review 08-4).
  if (!read) return <p className="orch-error" role="alert">The answer holds no schedules.</p>;
  const mine = truthful(read);
  if (mine.length === 0) return <p className="hint">No schedule runs this agent.</p>;
  return (
    <ul className="agent-schedules" aria-label={`Schedules of ${name}`}>
      {mine.map((schedule) => (
        <li key={schedule.id} data-schedule={schedule.id}>
          <div className="agent-schedule-head">
            <span className="mono">{schedule.id}</span> <ScheduleStatus row={schedule} />
            <button type="button" className="btn btn-subtle btn-sm" aria-label={`Edit ${schedule.id}`} onClick={() => onOpen({ editId: schedule.id })}>Edit</button>
          </div>
          <p data-field="description">{String(schedule.description ?? schedule.trigger ?? '')}</p>
          <NextFire row={schedule} />
        </li>
      ))}
    </ul>
  );
}

/**
 * The stored versions, newest first (SPEC-08 U2, scenario 11): one is compared
 * with the newest, and restored as a new version based on the one this editor
 * opened, so a version stored meanwhile is a conflict, not overwritten.
 */
function History({ name, live, opened, onRestored }: { name: string | null; live: boolean; opened: number | null; onRestored: (from: number, answer: unknown) => void }) {
  const query = useQuery('ax_orchestration', live && name ? { action: 'agentHistory', id: name } : null);
  const connection = useActiveConnection();
  const [compared, setCompared] = useState<number | null>(null);
  const [confirming, setConfirming] = useState<number | null>(null);
  const [refusal, setRefusal] = useState<string | null>(null);
  const restoring = useOnce();
  if (!name) return <p className="hint">A new agent has no history yet.</p>;
  if (!live) return <p className="hint">The version history is read through agent orchestration, which is off or not offered to this key.</p>;
  const restore = (version: number) => void restoring.run(async () => {
    if (opened === null) return;
    try {
      const result = await callTool(connection.id, 'ax_orchestration', restoreArgs(name, version, opened));
      setConfirming(null);
      if (result.isError) setRefusal(result.text || 'The restore was refused');
      else onRestored(version, result.structuredContent);
    } catch (e) {
      // A request that failed is said, never left as a dialog that does nothing (review 08-1).
      setConfirming(null);
      setRefusal(`The restore could not be sent: ${e instanceof Error ? e.message : String(e)}. Nothing was changed.`);
    }
  });
  return (
    <QueryView query={query} what={`the history of ${name}`} empty="No stored versions." lines={4}>
      {(value) => {
        const revisions = revisionsFrom(value);
        if (!revisions) return <p className="orch-error" role="alert">The answer holds no versions.</p>;
        const newest = revisions[0];
        const other = revisions.find((revision) => revision.version === compared);
        return (
          <div className="agent-history">
            {refusal && (
              <div className="orch-error" role="alert">
                <strong>{/conflict/i.test(refusal) ? 'A newer version is stored' : 'The restore was refused'}</strong>
                <p>{refusal}</p>
                {/conflict/i.test(refusal) && <p>Close the editor and open the agent again to restore from the newest version.</p>}
              </div>
            )}
            <table className="admin-table" aria-label={`Versions of ${name}`}>
              <thead><tr><th scope="col">Version</th><th scope="col">By</th><th scope="col">When</th><th scope="col"><span className="sr-only">Actions</span></th></tr></thead>
              <tbody>
                {revisions.map((revision) => (
                  <tr key={revision.version}>
                    <th scope="row" className="num">v{revision.version}{revision === newest ? ' (stored now)' : ''}</th>
                    <td>{revision.actor}</td>
                    <td>{revision.createdAt ? new Date(revision.createdAt).toLocaleString() : 'not recorded'}</td>
                    <td className="orch-facts">
                      {revision !== newest && (
                        <>
                          <button type="button" className="btn btn-subtle btn-sm" aria-pressed={compared === revision.version} onClick={() => setCompared(compared === revision.version ? null : revision.version)}>Compare v{revision.version}</button>
                          <button type="button" className="btn btn-secondary btn-sm" disabled={opened === null || restoring.busy} onClick={() => { setRefusal(null); setConfirming(revision.version); }}>Restore v{revision.version}</button>
                        </>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
            {other && newest && (
              <section className="agent-compare" aria-label="Compare versions">
                <div><h4>v{other.version}</h4><Code className="orch-log" tabIndex={0} aria-label={`v${other.version} of ${name}`} text={toSource(other.definition as Record<string, unknown>, 'yaml')} language="yaml" /></div>
                <div><h4>v{newest.version}, stored now</h4><Code className="orch-log" tabIndex={0} aria-label={`v${newest.version} of ${name}, stored now`} text={toSource(newest.definition as Record<string, unknown>, 'yaml')} language="yaml" /></div>
              </section>
            )}
            {confirming !== null && (
              <ConfirmDialog
                title={`Restore v${confirming} of ${name}?`}
                message={`v${confirming} is stored as a new version after v${opened ?? '?'}; no version is removed. This editor closes, and changes in it that are not saved are lost.`}
                confirmLabel="Restore"
                busy={restoring.busy}
                onCancel={() => setConfirming(null)}
                onConfirm={() => restore(confirming)}
              />
            )}
          </div>
        );
      }}
    </QueryView>
  );
}

const NAME_RULE = /^[a-z0-9][a-z0-9-]*$/;

/** `module.machine.defaultMaxCostUsd` of a `module` answer; null when the machine has none. */
function machineCap(answer: unknown): number | null {
  const cost = (answer as { module?: { machine?: { defaultMaxCostUsd?: unknown } } } | null)?.module?.machine?.defaultMaxCostUsd;
  return typeof cost === 'number' && Number.isFinite(cost) ? cost : null;
}

export interface StructuredAgentEditorProps {
  /** The agent to edit; null for a new one. */
  name: string | null;
  /** Names in use, so a new agent never replaces one without saying so. */
  taken: readonly string[];
  /** The machine's default cost cap, copied into a new agent (Q8-3); the editor's own module read can bring it later. */
  defaultMaxCostUsd?: number | null | undefined;
  /** The orchestration tool is offered to this key. */
  orchTool: boolean;
  /** The module is on: the orchestration sections run, not only store. */
  orchOn: boolean;
  onClose: () => void;
  onSaved: (name: string, answer: unknown) => void;
  /** An earlier version was restored as a new one; the editor's draft is no longer the stored agent. */
  onRestored?: (name: string, from: number, answer: unknown) => void;
}

/** One agent in sections, or as source; saved with `create` or `basedOn`. */
export function StructuredAgentEditor({ name, taken, defaultMaxCostUsd, orchTool, orchOn: pageOn, onClose, onSaved, onRestored }: StructuredAgentEditorProps) {
  const manage = useManage();
  // While open, the editor follows the module itself: it can be switched off elsewhere (U1).
  // A failed read keeps the page's state; it never turns the module on or off by itself.
  const moduleQuery = useQuery('ax_orchestration', orchTool ? { action: 'module' } : null, { refreshMs: 10_000 });
  const read = moduleQuery.result && !moduleQuery.result.isError ? orchestrationOn(moduleQuery.result.structuredContent) : null;
  const orchOn = read ?? pageOn;
  // The machine's default cost cap for a new agent (U6). The page's read may not have arrived, or failed,
  // when the editor opened: the editor's own read fills it while the draft is untouched (review 08-2).
  const moduleCap = moduleQuery.result && !moduleQuery.result.isError ? machineCap(moduleQuery.result.structuredContent) : undefined;
  const cap = moduleCap ?? defaultMaxCostUsd;
  const capFailure = !name && orchTool && typeof cap !== 'number' ? failureOf(moduleQuery) : null;
  const connection = useActiveConnection();
  // The pickers, readiness and preview read orchestration: only while it is on (SPEC-02 B21).
  const live = orchTool && orchOn;
  const contextOptions = useQuery('ax_orchestration', live ? { action: 'contextOptions' } : null, { maxAgeMs: 60_000 });
  const readiness = useQuery('ax_orchestration', live ? { action: 'vendors' } : null, { maxAgeMs: 60_000 });
  const [preview, setPreview] = useState<PreviewState | null>(null);
  const [previewVendor, setPreviewVendor] = useState('');
  const [prompt, setPrompt] = useState('');
  const previewing = useOnce();
  const [draft, setDraft] = useState<Draft | null>(name ? null : newAgentDraft('', defaultMaxCostUsd));
  // The draft as read or created: a draft that differs from it has changes that are not saved.
  const [loaded, setLoaded] = useState<Draft | null>(draft);
  const [discarding, setDiscarding] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [chosenSection, setSection] = useState<SectionId | 'preview'>('general');
  // The Preview section exists only while the module is on; switched off elsewhere, General is shown.
  const section: SectionId | 'preview' = chosenSection === 'preview' && !live ? 'general' : chosenSection;
  const [mode, setMode] = useState<'Form' | 'Source'>('Form');
  const [format, setFormat] = useState<SourceFormat>('yaml');
  const [source, setSource] = useState('');
  // Number fields whose text does not read, by path, kept while they are not shown (review 08-3).
  const [held, setHeld] = useState<Record<string, HeldNumber>>({});
  // Bumped when the stored version is taken: the fields shown are made again from it, so a
  // number field does not keep text it held over the replaced value (review 08-4).
  const [generation, setGeneration] = useState(0);
  // After Take the stored version or Keep my changes their buttons are gone: the focus moves
  // to the section heading or Save, never to the page under the drawer (review 08-5).
  const [refocus, setRefocus] = useState<'heading' | 'save' | null>(null);
  const headingRef = useRef<HTMLHeadingElement>(null);
  const saveRef = useRef<HTMLButtonElement>(null);
  const sourceRef = useRef<HTMLTextAreaElement>(null);
  const [refusal, setRefusal] = useState<Refusal | null>(null);
  const [stored, setStored] = useState<Draft | null>(null);
  const saving = useOnce();
  const reloading = useOnce();

  const load = useCallback(async (): Promise<Draft | null> => {
    if (!name) return null;
    const answer = await manage({ action: 'get', id: name });
    const read = draftFrom(answer.structuredContent);
    if (!read) throw new Error(`The answer for ${name} holds no frontmatter and body`);
    return read;
  }, [manage, name]);

  // An existing agent is read once, in full, before it is edited; a refresh never replaces the draft.
  useEffect(() => {
    if (!name) return;
    let live = true;
    load().then((read) => { if (live) { setDraft(read); setLoaded(read); setHeld({}); } }, (e: unknown) => { if (live) setLoadError(e instanceof Error ? e.message : 'It could not be read'); });
    return () => { live = false; };
  }, [name, load]);

  const sourceRead = useMemo(() => (mode === 'Source' ? fromSource(source, format) : null), [mode, source, format]);

  // A cap that arrives after a new editor opened is set while nothing was changed yet. In source
  // mode the source is what is saved: the cap goes into its text too, and a source that was
  // typed in counts as changed (review 08-4).
  useEffect(() => {
    if (name || !draft) return;
    const now = sourceRead ? (sourceRead.ok ? { ...draft, frontmatter: sourceRead.frontmatter } : null) : draft;
    if (!now || draftChanged(now, loaded)) return;
    const next = withMachineCap(now, cap);
    if (next === now) return;
    setDraft(next);
    setLoaded(next);
    if (sourceRead) setSource(toSource(next.frontmatter, format));
  }, [name, cap, draft, loaded, sourceRead, format]);

  const change = useCallback((path: string, value: unknown) => {
    setDraft((current) => (current ? { ...current, frontmatter: setPath(current.frontmatter, path, value) } : current));
    setRefusal(null);
  }, []);
  const hold = useCallback((path: string, entry: HeldNumber | null) => setHeld((current) => holdNumber(current, path, entry)), []);

  const toSourceMode = () => {
    if (!draft) return;
    setSource(toSource(draft.frontmatter, format));
    setMode('Source');
  };
  /** Back to the form only from text that reads; otherwise the line is named and the text stays. */
  const toFormMode = () => {
    if (!draft || !sourceRead) return;
    if (!sourceRead.ok) return;
    setDraft({ ...draft, frontmatter: sourceRead.frontmatter });
    setMode('Form');
  };
  const switchFormat = (next: SourceFormat) => {
    if (!sourceRead?.ok) return;
    setFormat(next);
    setSource(toSource(sourceRead.frontmatter, next));
  };

  // The frontmatter that would be saved now.
  const current: Draft | null = draft && sourceRead?.ok ? { ...draft, frontmatter: sourceRead.frontmatter } : draft;
  // A value replaced under a held number (in source mode, say) ends its problem (review 08-1).
  const currentFrontmatter = current?.frontmatter;
  useEffect(() => {
    if (currentFrontmatter) setHeld((h) => heldStill(h, currentFrontmatter));
  }, [currentFrontmatter]);
  const problems = Object.keys(held);
  const agentName = typeof current?.frontmatter.name === 'string' ? current.frontmatter.name.trim() : '';
  const description = typeof current?.frontmatter.description === 'string' ? current.frontmatter.description.trim() : '';
  const renamed = current ? renameProblem(name, current.frontmatter) : null;
  const blocker = !current ? 'Loading'
    : sourceRead && !sourceRead.ok ? `The source does not read${sourceRead.line ? ` at line ${sourceRead.line}` : ''}: ${sourceRead.error}`
      : problems.length > 0 ? `Fix ${problems.join(', ')}`
        : renamed ? renamed
        : !NAME_RULE.test(agentName) ? 'A name of a-z, 0-9 and - is needed'
          : description === '' ? 'A description is needed: it says when the agent is used'
            : !name && taken.includes(agentName) ? `An agent named ${agentName} exists already. Open it to change it.`
              : null;

  const save = () => void saving.run(async () => {
    if (!current || blocker) return;
    setRefusal(null);
    try {
      const answer = await manage(draftSaveArgs(current));
      onSaved(agentName, answer.structuredContent);
    } catch (e) {
      const found = saveRefusal(e instanceof Error ? e.message : 'The change was refused');
      setRefusal(found);
    }
  });

  // A conflict: read the stored version and show it beside the draft.
  const reload = () => void reloading.run(async () => {
    try {
      setStored(await load());
    } catch (e) {
      setRefusal({ kind: 'other', message: `It could not be read again: ${e instanceof Error ? e.message : String(e)}. The draft is kept.`, advice: '' });
    }
  });

  // Closing with changes that are not saved asks first: Escape, the backdrop, Cancel and Close (review 08-2).
  // A schedule form is a dialog of its own over this editor, with its own question (review 08-5).
  const changed = draftChanged(current, loaded) || (sourceRead !== null && !sourceRead.ok) || problems.length > 0;
  // While Save is in flight the editor does not close, as the run dialog does: its late answer would
  // otherwise close an editor opened after it, with that editor's draft (review 08-4).
  const requestClose = () => {
    if (saving.busy) return;
    if (changed) setDiscarding(true); else onClose();
  };
  useEffect(() => {
    if (!refocus) return;
    setRefocus(null);
    const save = saveRef.current && !saveRef.current.disabled ? saveRef.current : null;
    const target = refocus === 'save' ? save ?? headingRef.current ?? sourceRef.current : headingRef.current ?? sourceRef.current ?? save;
    target?.focus();
  }, [refocus]);
  // Closing the tab or reloading with changes that are not saved warns, as Settings does (review 08-3).
  useEffect(() => {
    if (!changed) return;
    const warn = (e: BeforeUnloadEvent) => e.preventDefault();
    window.addEventListener('beforeunload', warn);
    return () => window.removeEventListener('beforeunload', warn);
  }, [changed]);

  const unknown = current ? unknownKeys(current.frontmatter) : [];
  const sectionInfo = section === 'preview' ? { title: 'Preview' } : SECTIONS.find((s) => s.id === section) ?? SECTIONS[0]!;
  const shared = { onChange: change } as const;

  // The preview of the draft as it would be saved (U4). Asked for, not sent on each key.
  const previewKey = current ? JSON.stringify(previewArgs(current, previewVendor, prompt)) : '';
  const runPreview = () => void previewing.run(async () => {
    // No orchestration call while the module is off (SPEC-02 B21; review 08-1).
    if (!current || !live) return;
    const args = previewArgs(current, previewVendor, prompt);
    const key = JSON.stringify(args);
    try {
      const result = await callTool(connection.id, 'ax_orchestration', args);
      const value = result.structuredContent;
      if (result.isError) setPreview({ key, error: result.text || 'The preview was refused' });
      else if (value && typeof value === 'object' && !Array.isArray(value)) setPreview({ key, value: value as Record<string, unknown> });
      else setPreview({ key, error: 'The answer holds no preview' });
    } catch (e) {
      setPreview({ key, error: e instanceof Error ? e.message : String(e) });
    }
  });
  const shownPreview = preview && 'value' in preview ? preview.value : null;
  const vendorsFailure = failureOf(readiness);
  const previewVendors = vendorsFailure ? null : readinessFrom(readiness.result?.structuredContent);
  const vendorsProblem = vendorsFailure ? `The vendors could not be read: ${vendorsFailure}. The agent's own vendor can still be previewed.`
    : readiness.result && !previewVendors ? "The answer holds no readiness per vendor. The agent's own vendor can still be previewed."
      : null;
  const stale = preview !== null && preview.key !== previewKey;
  const previewNote = stale ? <p className="orch-degraded" role="status">The draft changed since this preview. Preview again to see it as it is now.</p> : null;
  const previewError = preview && 'error' in preview
    ? <div className="orch-error" role="alert"><strong>The preview could not be made</strong><p>{preview.error}</p><p>Saving is not blocked by it.</p></div>
    : null;

  const body = (d: Draft) => {
    const p = { draft: d, ...shared };
    switch (section) {
      case 'general':
        return (
          <div className="drawer-meta">
            <TextField {...p} path="name" label="Name" hint="a-z, 0-9 and -; the file name" mono disabled={name !== null} />
            <TextField {...p} path="displayName" label="Display name" hint="empty: the name" />
            <ChoiceField {...p} path="kind" label="Kind" options={[['template', 'Template: only a parent']]} unset="Agent: runs" />
            <TextField {...p} path="parent" label="Parent agent" hint="inherits its settings; may only narrow them" mono />
            <TextField {...p} path="description" label="Description" hint="when to use this agent" wide />
            <ListField {...p} path="tags" label="Tags" />
            <TextField {...p} path="owner" label="Owner" />
            <div className="admin-field drawer-toggles">
              <label className="toggle-line"><Switch checked={d.frontmatter.enabled !== false} label="On" onChange={(on) => change('enabled', on)} /> On</label>
            </div>
          </div>
        );
      case 'instructions':
        return (
          <div className="drawer-body">
            <div className="drawer-pane">
              <label htmlFor="agent-body" className="drawer-pane-label">Instructions <span className="admin-field-hint">Markdown</span></label>
              <textarea id="agent-body" className="drawer-textarea" value={d.body} onChange={(e) => { setDraft({ ...d, body: e.target.value }); setRefusal(null); }} spellCheck />
            </div>
            <div className="drawer-pane drawer-preview" aria-label="Preview">
              <span className="drawer-pane-label">Preview</span>
              <div className="drawer-preview-body"><Markdown text={d.body} /></div>
            </div>
          </div>
        );
      case 'vendor':
        return (
          <div className="drawer-meta">
            {live ? <VendorChoice draft={d} readiness={readiness} onChange={change} /> : <TextField {...p} path="vendor" label="Vendor" hint="for example claude" mono />}
            <TextField {...p} path="model" label="Model" hint="the vendor's own model name; ax has no model catalog; empty: the vendor's default" mono />
            <FallbacksField draft={d} onChange={change} />
            <div className="admin-field drawer-wide">
              <span className="admin-field-label">Vendor overrides</span>
              <p className="hint">{Object.keys((getPath(d.frontmatter, 'vendorOverrides') as Record<string, unknown> | undefined) ?? {}).join(', ') || 'None.'} An override changes the model, tools, permissions, budget or execution for one vendor; change them in source mode.</p>
            </div>
          </div>
        );
      case 'context':
        return (
          <div className="drawer-meta">
            {live
              ? <ContextPicker draft={d} path="memory.tags" field={null} kind="memoryTags" label="Memory tags" options={contextOptions} preview={stale ? null : shownPreview} onChange={change} />
              : <ListField {...p} path="memory.tags" label="Memories with these tags" />}
            <NumberInput {...p} path="memory.maxItems" label="At most this many memories" rule={{ integer: true, min: 1 }} held={held['memory.maxItems']} onHold={hold} />
            <MemoryScopes draft={d} onChange={change} />
            <NumberInput {...p} path="context.maxTokens" label="Context tokens" hint="empty: 8,000" rule={{ integer: true, min: 1 }} held={held['context.maxTokens']} onHold={hold} />
            <div className="admin-field drawer-toggles">
              <label className="toggle-line"><Switch checked={getPath(d.frontmatter, 'context.matching') === true} label="Add what the task text matches" onChange={(on) => change('context.matching', on)} /> Add what the task text matches</label>
              <label className="toggle-line"><Switch checked={getPath(d.frontmatter, 'context.required') === true} label="A run fails without its context" onChange={(on) => change('context.required', on || undefined)} /> A run fails without its context</label>
            </div>
            <p className="hint drawer-wide">With matching off, a run gets what is named here and the team rules that always apply.</p>
          </div>
        );
      case 'skills':
        return (
          <div className="drawer-meta">
            {live ? (
              <>
                <ContextPicker draft={d} path="skills" field="skills" kind="skills" label="Skills" options={contextOptions} preview={stale ? null : shownPreview} onChange={change} />
                <ContextPicker draft={d} path="rules" field="rules" kind="rules" label="Rules" options={contextOptions} preview={stale ? null : shownPreview} onChange={change} />
                <p className="hint drawer-wide">Inherited items are shown after a preview. Team rules that always apply are added to every run.</p>
              </>
            ) : (
              <>
                <ListField {...p} path="skills" label="Skills" hint="comma-separated names" />
                <ListField {...p} path="rules" label="Rules" hint="comma-separated ids" />
              </>
            )}
          </div>
        );
      case 'specs':
        return (
          <div className="drawer-meta">
            {live ? (
              <>
                <ContextPicker draft={d} path="specs" field="specs" kind="specs" label="Specs" options={contextOptions} preview={stale ? null : shownPreview} onChange={change} />
                <ContextPicker draft={d} path="plans" field="plans" kind="plans" label="Plans" options={contextOptions} preview={stale ? null : shownPreview} onChange={change} />
              </>
            ) : (
              <>
                <ListField {...p} path="specs" label="Specs" hint="comma-separated ids" />
                <ListField {...p} path="plans" label="Plans" hint="comma-separated ids" />
              </>
            )}
          </div>
        );
      case 'permissions':
        return (
          <div className="drawer-meta">
            <ChoiceField {...p} path="permissions.filesystem" label="Files" options={[['none', 'None'], ['read', 'Read'], ['write', 'Read and write']]} />
            <NetworkField draft={d} onChange={change} />
            <FlagField {...p} path="permissions.gitCommit" label="Git commit" />
            <FlagField {...p} path="permissions.gitPush" label="Git push" />
            <ListField {...p} path="permissions.gitBranches" label="Git branches" hint="comma-separated; empty: any" />
            <FlagField {...p} path="permissions.deploy" label="Deploy" />
            <ListField {...p} path="tools" label="Allowed tools" hint="comma-separated; empty: all tools of the runtime" />
            <ListField {...p} path="disallowedTools" label="Denied tools" />
            {live && (
              <div className="admin-field drawer-wide agent-enforcement">
                <span className="admin-field-label">What the runtime enforces</span>
                <div className="orch-facts">
                  <button type="button" className="btn btn-secondary btn-sm" disabled={previewing.busy} aria-busy={previewing.busy} onClick={runPreview}>{previewing.busy ? 'Checking…' : shownPreview ? 'Check again' : 'Check enforcement'}</button>
                  <span className="hint">For the agent's vendor, or the one chosen under Preview.</span>
                </div>
                {previewNote}
                {previewError}
                {shownPreview && <ControlsTable preview={shownPreview} />}
              </div>
            )}
            <div className="admin-field drawer-wide">
              <span className="admin-field-label">Grants</span>
              <p className="hint">{Object.keys((getPath(d.frontmatter, 'grants') as Record<string, unknown> | undefined) ?? {}).join(', ') || 'None.'} Grants are an operator's decision: change them in source mode; the environment checks the role.</p>
            </div>
          </div>
        );
      case 'execution':
        return (
          <div className="drawer-meta">
            <FlagField {...p} path="executionPolicy.requiresApproval" label="Needs approval before it runs" />
            <NumberInput {...p} path="executionPolicy.timeoutSecs" label="Timeout (seconds)" rule={{ integer: true, min: 1 }} held={held['executionPolicy.timeoutSecs']} onHold={hold} />
            <NumberInput {...p} path="executionPolicy.maxRetries" label="Retries" rule={{ integer: true, min: 0 }} held={held['executionPolicy.maxRetries']} onHold={hold} />
            <FlagField {...p} path="executionPolicy.keepWorktree" label="Keep the run's worktree" />
            <ListField {...p} path="executionPolicy.env" label="Environment variables" hint="names; each needs the grant env:NAME" />
          </div>
        );
      case 'budget':
        return (
          <div className="drawer-meta">
            <NumberInput {...p} path="budget.maxCostUsd" label="Max cost per run (USD)" rule={{ min: 0 }} held={held['budget.maxCostUsd']} onHold={hold} />
            <NumberInput {...p} path="budget.maxInputTokens" label="Max input tokens" rule={{ integer: true, min: 1 }} held={held['budget.maxInputTokens']} onHold={hold} />
            <NumberInput {...p} path="budget.maxOutputTokens" label="Max output tokens" rule={{ integer: true, min: 1 }} held={held['budget.maxOutputTokens']} onHold={hold} />
            <NumberInput {...p} path="budget.maxDurationSecs" label="Max duration (seconds)" rule={{ integer: true, min: 1 }} held={held['budget.maxDurationSecs']} onHold={hold} />
            <NumberInput {...p} path="maxTurns" label="Max turns" rule={{ integer: true, min: 1 }} held={held['maxTurns']} onHold={hold} />
          </div>
        );
      case 'scheduling':
        return <Scheduling name={name} tool={orchTool} module={orchOn} />;
      case 'history':
        return <History name={name} live={live} opened={draft?.version ?? null} onRestored={(from, answer) => (onRestored ? onRestored(name ?? '', from, answer) : onClose())} />;
      case 'preview':
        return (
          <div className="agent-preview-panel">
            <div className="drawer-meta">
              <div className="admin-field drawer-wide">
                <label htmlFor="agent-preview-vendor">Vendor</label>
                <select id="agent-preview-vendor" className="settings-input" value={previewVendor} onChange={(e) => setPreviewVendor(e.target.value)} aria-describedby={vendorsProblem ? 'agent-preview-vendors-problem' : undefined}>
                  <option value="">The agent's vendor</option>
                  {(previewVendors ?? []).map((row) => <option key={row.vendor} value={row.vendor}>{row.name}{row.runnable ? '' : ' (not runnable here)'}</option>)}
                </select>
                {/* A failed read is said with its reason, never shown as no vendors (review 08-2). */}
                {vendorsProblem && <span className="admin-field-hint agent-field-error" id="agent-preview-vendors-problem" role="alert">{vendorsProblem}</span>}
              </div>
              <div className="admin-field drawer-wide">
                <label htmlFor="agent-preview-prompt">Task text <span className="admin-field-hint">(what a run would be asked)</span></label>
                <input id="agent-preview-prompt" className="settings-input" value={prompt} onChange={(e) => setPrompt(e.target.value)} />
              </div>
            </div>
            <div className="orch-facts">
              <button type="button" className="btn btn-secondary" disabled={previewing.busy} aria-busy={previewing.busy} onClick={runPreview}>{previewing.busy ? 'Previewing…' : preview ? 'Preview again' : 'Preview the draft'}</button>
              <span className="hint">The draft as it would be saved, made by the functions a run uses. Nothing is stored or run.</span>
            </div>
            {previewNote}
            {previewError}
            {shownPreview && <PreviewView preview={shownPreview} />}
          </div>
        );
      case 'advanced':
        return (
          <div className="drawer-meta">
            {LIST_MODE_FIELDS.map((field) => (
              <ChoiceField key={field} {...p} path={`listMode.${field}`} label={`${field}: with the parent's list`} options={[['append', 'Append']]} unset="Replace" />
            ))}
            <p className="hint drawer-wide">Metadata, grants, vendor overrides and keys ax does not know are edited as source: switch Edit as to Source.{unknown.length > 0 ? ` Kept as written: ${unknown.join(', ')}.` : ''}</p>
          </div>
        );
    }
  };

  return (
    <Dialog
      variant="drawer"
      title={name ? `Edit ${name}` : 'New agent'}
      subtitle="Project scope. Saved in the project's policy; keys ax does not know are kept."
      onClose={requestClose}
      footer={
        <div className="admin-actions admin-actions--end">
          {blocker && current && <span className="drawer-error" role="status">{blocker}</span>}
          <button type="button" className="btn btn-subtle" onClick={requestClose} disabled={saving.busy}>Cancel</button>
          <button ref={saveRef} type="button" className="btn" disabled={blocker !== null || saving.busy} aria-busy={saving.busy} onClick={save}>{saving.busy ? 'Saving…' : 'Save'}</button>
        </div>
      }
    >
      {!draft ? (loadError ? <div className="orch-error" role="alert"><strong>{name} could not be read</strong><p>{loadError}</p></div> : <Skeleton lines={10} />) : (
        // Read-only while Save is in flight: a closed editor would drop what was typed after the click (review 08-3).
        <fieldset className="drawer-editor agent-editor" disabled={saving.busy} aria-busy={saving.busy}>
          <div className="orch-facts">
            <Segmented label="Edit as" value={mode} options={['Form', 'Source'] as const} onChange={(next) => (next === 'Source' ? toSourceMode() : toFormMode())} />
            {mode === 'Source' && <Segmented label="Source format" value={format} options={['yaml', 'json'] as const} render={(f) => f.toUpperCase()} onChange={switchFormat} />}
            {unknown.length > 0 && <span className="hint">Kept as written: <span className="mono">{unknown.join(', ')}</span></span>}
          </div>
          {/* The note follows what would be saved: in source mode, the source (review 08-4). */}
          {capFailure && current && getPath(current.frontmatter, 'budget.maxCostUsd') === undefined && (
            <p className="orch-degraded" role="note">The machine's default cost cap could not be read: {capFailure}. This agent has no cost cap until one is set under Budget.</p>
          )}
          {!orchOn && <p className="orch-degraded" role="note">Agent orchestration is off: Vendor and model, Permissions, Execution, Budget and Scheduling are stored; nothing runs.</p>}
          {refusal && (
            <div className="orch-error" role="alert">
              <strong>{refusal.kind === 'exists' ? 'That name is taken' : refusal.kind === 'conflict' ? 'A newer version is stored' : 'The change was refused'}</strong>
              <p>{refusal.message}</p>
              {refusal.advice && <p>{refusal.advice} The draft is kept.</p>}
              {refusal.kind === 'conflict' && name && <button type="button" className="btn btn-secondary btn-sm" disabled={reloading.busy} aria-busy={reloading.busy} onClick={reload}>{reloading.busy ? 'Reloading…' : 'Reload and compare'}</button>}
            </div>
          )}
          {stored && (
            <section className="orch-compare" aria-label="Stored version">
              <h3>Stored now{stored.version !== null ? ` (v${stored.version})` : ''}</h3>
              <Code className="orch-log" tabIndex={0} aria-label="The stored version" text={`${toSource(stored.frontmatter, 'yaml')}---\n${stored.body}`} language="yaml" />
              <div className="orch-facts">
                <button type="button" className="btn btn-secondary btn-sm" onClick={() => { setDraft(stored); setLoaded(stored); setHeld({}); setGeneration((g) => g + 1); setStored(null); setRefusal(null); setMode('Form'); setRefocus('heading'); }}>Take the stored version</button>
                <button type="button" className="btn btn-subtle btn-sm" onClick={() => { setDraft((d) => (d ? { ...d, version: stored.version } : d)); setStored(null); setRefusal(null); setRefocus('save'); }}>Keep my changes</button>
              </div>
              <p className="hint">Keeping your changes saves them over v{stored.version ?? '?'}.</p>
            </section>
          )}
          {mode === 'Source' ? (
            <div className="drawer-body">
              <div className="drawer-pane">
                <label htmlFor="agent-source" className="drawer-pane-label">Frontmatter <span className="admin-field-hint">{format.toUpperCase()}</span></label>
                <textarea ref={sourceRef} id="agent-source" className="drawer-textarea orch-source" spellCheck={false} value={source} aria-invalid={sourceRead !== null && !sourceRead.ok} onChange={(e) => { setSource(e.target.value); setRefusal(null); }} />
                <span className="admin-field-hint" role={sourceRead && !sourceRead.ok ? 'alert' : undefined}>
                  {sourceRead && !sourceRead.ok ? `Line ${sourceRead.line ?? '?'}: ${sourceRead.error}. The form stays as it was until this reads.` : 'Every key is kept, also keys ax does not know.'}
                </span>
              </div>
              <div className="drawer-pane">
                <label htmlFor="agent-source-body" className="drawer-pane-label">Instructions <span className="admin-field-hint">Markdown</span></label>
                <textarea id="agent-source-body" className="drawer-textarea" value={draft.body} onChange={(e) => { setDraft({ ...draft, body: e.target.value }); setRefusal(null); }} />
              </div>
            </div>
          ) : (
            <div className="agent-editor-layout">
              <nav className="agent-editor-nav" aria-label="Sections">
                {SECTIONS.map((s) => (
                  <button key={s.id} type="button" className="agent-editor-tab" aria-current={s.id === section ? 'true' : undefined} onClick={() => setSection(s.id)}>{s.title}</button>
                ))}
                {live && <button type="button" className="agent-editor-tab agent-editor-tab--preview" aria-current={section === 'preview' ? 'true' : undefined} onClick={() => setSection('preview')}>Preview</button>}
              </nav>
              <section key={generation} className="agent-editor-section" aria-label={sectionInfo.title}>
                <h3 ref={headingRef} className="agent-editor-heading" tabIndex={-1}>{sectionInfo.title}</h3>
                {body(draft)}
              </section>
            </div>
          )}
        </fieldset>
      )}
      {discarding && (
        <ConfirmDialog
          title="Discard unsaved changes?"
          message={`The changes to ${name ?? 'this new agent'} are not saved. Discarding them closes the editor; what is stored stays as it is.`}
          confirmLabel="Discard"
          cancelLabel="Keep editing"
          onCancel={() => setDiscarding(false)}
          onConfirm={() => { setDiscarding(false); onClose(); }}
        />
      )}
    </Dialog>
  );
}
