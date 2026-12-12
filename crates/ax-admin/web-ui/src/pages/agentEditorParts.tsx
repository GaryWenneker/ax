// The parts of the structured agent editor that read the server (SPEC-08 U3,
// U4, U5): the context pickers, the vendor choice with readiness, and the
// preview with each control's enforcement. Each is shown only while the module
// is on; with it off the editor keeps its plain fields and makes no
// orchestration call (SPEC-02 B21).
import { useState } from 'react';
import Code from '../components/Code';
import { getPath, listValue, type Draft } from '../agentDraft';
import {
  contextItems, controlText, controlsFrom, filterItems, itemOrigins, readinessFrom, readinessText,
  type ContextKind, type VendorReadiness,
} from '../agentEditorModel';
import { QueryView } from '../components/QueryView';
import type { Query } from '../store/hooks';
import { failureOf } from '../viewState';
import { limitText } from '../runDialogModel';
import { FormField } from '../ui/Form';
import { VirtualItems } from '../ui/VirtualList';

type OnChange = (path: string, value: unknown) => void;

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

const ownList = (draft: Draft, path: string): string[] => {
  const value = getPath(draft.frontmatter, path);
  if (Array.isArray(value)) return value.map(String);
  return typeof value === 'string' ? listValue(value) ?? [] : [];
};

/** A preview the editor holds: what it was asked for, and the answer or why there is none. */
export type PreviewState = { key: string; value: Record<string, unknown> } | { key: string; error: string };

/** A picker for one kind of context: search, a scope filter, and a checkbox per item (U3). */
export function ContextPicker({ draft, path, field, kind, label, options, preview, onChange }: {
  draft: Draft;
  path: string;
  /** The field of the resolved agent this list merges into (`skills`, `memory.tags` has none). */
  field: string | null;
  kind: ContextKind;
  label: string;
  options: Query;
  preview: Record<string, unknown> | null;
  onChange: OnChange;
}) {
  const [query, setQuery] = useState('');
  const [scope, setScope] = useState('all');
  const own = ownList(draft, path);
  const id = `agent-pick-${path.replace(/\./g, '-')}`;
  const toggle = (item: string, on: boolean) => onChange(path, on ? [...own.filter((x) => x !== item), item] : own.filter((x) => x !== item));
  const resolved = preview && isObject(preview.resolved) ? preview.resolved : null;
  const selected = field && resolved ? itemOrigins(field, own, resolved, preview?.origins) : own.map((item) => ({ id: item, origin: 'set here' }));
  return (
    <fieldset className="form-field form-field--wide form-group agent-picker">
      <legend className="form-label">{label}</legend>
      <QueryView query={options} what="the items an agent can select" empty="" lines={3}>
        {(value) => {
          const items = contextItems(value, kind);
          if (!items) return <p className="orch-error" role="alert">The answer holds no {label.toLowerCase()} list.</p>;
          const shown = filterItems(items, { query, scope });
          const missing = own.filter((item) => !items.some((known) => known.id === item));
          return (
            <>
              <div className="agent-picker-filters">
                <label className="sr-only" htmlFor={`${id}-search`}>Search {label.toLowerCase()}</label>
                <input id={`${id}-search`} className="settings-input" type="search" data-escape-clears placeholder={`Search ${label.toLowerCase()}`} value={query} onChange={(e) => setQuery(e.target.value)}
                  onKeyDown={(e) => { if (e.key === 'Escape' && query !== '') { e.preventDefault(); setQuery(''); } }} />
                {kind !== 'specs' && kind !== 'plans' && kind !== 'memoryTags' && (
                  <>
                    <label className="sr-only" htmlFor={`${id}-scope`}>Scope of {label.toLowerCase()}</label>
                    <select id={`${id}-scope`} className="settings-input" value={scope} onChange={(e) => setScope(e.target.value)}>
                      <option value="all">All scopes</option>
                      <option value="project">This project</option>
                      <option value="global">Global</option>
                    </select>
                  </>
                )}
              </div>
              <VirtualItems items={shown} what="items">{(shown) => (<ul className="agent-picker-list">
                {shown.length === 0 && <li className="hint">{items.length === 0 ? `This project has no ${label.toLowerCase()}.` : 'Nothing matches.'}</li>}
                {shown.map((item) => (
                  <li key={item.id}>
                    <label className="toggle-line">
                      <input type="checkbox" checked={own.includes(item.id)} onChange={(e) => toggle(item.id, e.target.checked)} />
                      <span className="mono">{item.id}</span>
                      {item.detail && <span className="hint">{item.detail}</span>}
                      {item.note && <span className="hint">({item.note})</span>}
                    </label>
                  </li>
                ))}
              </ul>)}</VirtualItems>
              {missing.length > 0 && <p className="agent-field-error" role="alert">Not in this project: {missing.join(', ')}. A save is refused until they exist or are removed.</p>}
            </>
          );
        }}
      </QueryView>
      {selected.length > 0 && (
        <VirtualItems items={selected} what="items">{(shown) => (<ul className="agent-picker-selected" aria-label={`${label} the agent gets`}>
          {shown.map((row) => <li key={row.id}><span className="mono">{row.id}</span> <span className="hint">{row.origin}</span></li>)}
        </ul>)}</VirtualItems>
      )}
    </fieldset>
  );
}

/** The vendor: a choice among the vendors ax knows, each with its readiness (U5). When the
 * vendors cannot be read, the vendor can still be typed: a failed read does not block Save. */
export function VendorChoice({ draft, readiness, onChange }: { draft: Draft; readiness: Query; onChange: OnChange }) {
  const value = typeof draft.frontmatter.vendor === 'string' ? draft.frontmatter.vendor : '';
  const failed = failureOf(readiness);
  const rows = failed ? null : readinessFrom(readiness.result?.structuredContent);
  const chosen: VendorReadiness | undefined = rows?.find((row) => row.vendor === value);
  const note = rows
    ? (chosen ? readinessText(chosen) : value ? 'ax knows no vendor by this name.' : 'A vendor that is not runnable here can be stored; it cannot run here.')
    : failed ? `The vendors could not be read: ${failed}. The vendor can still be typed and saved.`
      : readiness.result ? 'The answer holds no readiness per vendor. The vendor can still be typed and saved.'
        : 'Reading the vendors and their readiness…';
  return (
    <FormField id="agent-vendor" label="Vendor">
      {rows ? (
        <select id="agent-vendor" className="settings-input" value={value} aria-describedby="agent-vendor-note" onChange={(e) => onChange('vendor', e.target.value || undefined)}>
          <option value="">Inherited or the machine default</option>
          {rows.map((row) => <option key={row.vendor} value={row.vendor}>{row.name}{row.runnable ? '' : ' (not runnable here)'}</option>)}
          {value && !chosen && <option value={value}>{value} (unknown here)</option>}
        </select>
      ) : (
        <input id="agent-vendor" className="settings-input settings-input--mono" value={value} placeholder="Inherited or the machine default" aria-describedby="agent-vendor-note"
          onChange={(e) => onChange('vendor', e.target.value.trim() || undefined)} />
      )}
      <p className="form-help" id="agent-vendor-note" data-testid="vendor-readiness" role={!rows && (failed || readiness.result) ? 'alert' : undefined}>{note}</p>
    </FormField>
  );
}

/** Each control with whether the vendor's runtime enforces it (U4, scenario 5). */
export function ControlsTable({ preview }: { preview: Record<string, unknown> }) {
  const rows = controlsFrom(preview.controls);
  const vendor = isObject(preview.readiness) && typeof preview.readiness.vendor === 'string' ? preview.readiness.vendor : null;
  if (!rows) return <p className="orch-error" role="alert">The preview holds no controls.</p>;
  return (
    <table className="admin-table agent-controls" aria-label={vendor ? `Controls on ${vendor}` : 'Controls'}>
      <thead><tr><th scope="col">Control</th><th scope="col">On {vendor ?? 'no runtime'}</th></tr></thead>
      <tbody>
        {/* fixed-list: the controls of one runtime, a fixed set */}
        {rows.map((row) => {
          const said = controlText(row);
          return <tr key={row.key}><th scope="row">{row.label}</th><td className={`agent-control agent-control--${said.tone}`}>{said.text}</td></tr>;
        })}
      </tbody>
    </table>
  );
}

const list = (value: unknown): string[] => (Array.isArray(value) ? value.map(String) : []);

/** The preview of the draft (U4): readiness, controls, cost bound, limits and the context a run would get. */
export function PreviewView({ preview }: { preview: Record<string, unknown> }) {
  const readiness = isObject(preview.readiness) ? preview.readiness : {};
  const blockers = list(readiness.blockers);
  const cost = isObject(preview.cost) ? preview.cost : {};
  const limits = isObject(preview.limits) ? preview.limits : {};
  const context = isObject(preview.context) ? preview.context : {};
  return (
    <div className="agent-preview">
      {readiness.runnable === true
        ? <p className="orch-facts" role="status">Ready to run with {String(readiness.vendor)}.</p>
        : (
          <div className="orch-degraded" role="status">
            <strong>Not ready to run</strong>
            // fixed-list: the reasons one agent cannot run
            <ul>{blockers.map((blocker) => <li key={blocker}>{blocker}</li>)}</ul>
          </div>
        )}
      <ControlsTable preview={preview} />
      <dl className="orch-dl">
        <dt>Cost bound</dt>
        <dd>{typeof cost.boundUsd === 'number' ? `$${cost.boundUsd} (${String(cost.from)})` : 'None: no cap on the agent and no machine default'}</dd>
        <dt>Turns</dt><dd>{limitText(limits, 'maxTurns', '')}</dd>
        <dt>Timeout</dt><dd>{limitText(limits, 'timeoutSecs', ' s')}</dd>
        <dt>Approval</dt><dd>{limits.requiresApproval === true ? 'Needed before it runs' : 'Not needed'}</dd>
      </dl>
      <h4>Context a run gets</h4>
      {context.built === false
        ? <p className="orch-error" role="alert">The context could not be built: {String(context.error ?? 'no reason given')}</p>
        : (
          <>
            <dl className="orch-dl">
              <dt>Rules</dt><dd className="mono">{list(context.matchedRules).join(', ') || 'None'}</dd>
              <dt>Skills</dt><dd className="mono">{list(context.matchedSkills).join(', ') || 'None'}</dd>
            </dl>
            {typeof context.note === 'string' && <p className="hint">{context.note}</p>}
            {typeof context.text === 'string' && context.text !== '' && (
              <details><summary>The text, as the run receives it</summary><Code className="orch-log" tabIndex={0} aria-label="The context text" text={context.text} language="markdown" /></details>
            )}
          </>
        )}
    </div>
  );
}
