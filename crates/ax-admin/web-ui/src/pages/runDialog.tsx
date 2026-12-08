// The run dialog of an agent (agent-orchestration-overhaul SPEC-08 U9, scenario 9):
// the prompt, a vendor among the runnable ones, the preview for that prompt,
// Start refused with its reason until validation and the preview allow it, an
// operator's acceptance of controls the runtime does not enforce, and the
// started run's state. It is opened only while the module is on.
import { useEffect, useRef, useState } from 'react';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import { readinessFrom } from '../agentEditorModel';
import { runStartArgs, runStateText, startProblem, unacceptedLabels, vendorChoice, type HeldPreview, type Validation } from '../runDialogModel';
import { useStore } from '../store/hooks';
import { useOnce } from '../useOnce';
import Dialog from '../ui/Dialog';
import { Skeleton } from '../ui/Layout';
import { PreviewView } from './agentEditorParts';

const TOOL = 'ax_orchestration';

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** One read; a refusal or a failed request is thrown with its words, never turned into an empty answer. */
function useRead() {
  const connection = useActiveConnection();
  return async (args: Record<string, unknown>): Promise<unknown> => {
    const result = await callTool(connection.id, TOOL, args);
    if (result.isError) throw new Error(result.text || 'The environment refused the request');
    return result.structuredContent;
  };
}

const message = (error: unknown) => (error instanceof Error ? error.message : String(error));

export function RunDialog({ id, agentVendor, definition, onClose }: {
  id: string;
  /** The vendor the agent resolves to, chosen first when it can run. */
  agentVendor: string | null;
  /** The stored definition, checked as a save checks it before Start. */
  definition: Record<string, unknown>;
  onClose: () => void;
}) {
  const read = useRead();
  const store = useStore();
  const [prompt, setPrompt] = useState('');
  const [vendors, setVendors] = useState<{ options: string[]; chosen: string | null } | { error: string } | null>(null);
  const [vendor, setVendor] = useState<string | null>(null);
  const [validation, setValidation] = useState<Validation | null>(null);
  const [preview, setPreview] = useState<HeldPreview | null>(null);
  const [accepted, setAccepted] = useState(false);
  const [refusal, setRefusal] = useState<string | null>(null);
  const [run, setRun] = useState<{ id: string; state: string; over: boolean } | null>(null);
  const [runError, setRunError] = useState<string | null>(null);
  // Each read of the started run, so a failed read schedules the next one (review 08-1).
  const [reads, setReads] = useState(0);
  // Try again on a failed check or preview reads it again (review 08-2).
  const [checks, setChecks] = useState(0);
  const [previewReads, setPreviewReads] = useState(0);
  // Try again on a failed vendors read reads them again (review 08-3).
  const [vendorReads, setVendorReads] = useState(0);
  const starting = useOnce();
  const key = `${vendor ?? ''}\n${prompt}`;
  const latestKey = useRef(key);
  latestKey.current = key;

  // The vendors that can run here, on open and on Try again.
  useEffect(() => {
    let live = true;
    read({ action: 'vendors' }).then((answer) => {
      if (!live) return;
      const rows = readinessFrom(answer);
      if (!rows) { setVendors({ error: 'the answer holds no readiness per vendor' }); return; }
      const choice = vendorChoice(rows, agentVendor);
      setVendors(choice);
      setVendor(choice.chosen);
    }, (e) => live && setVendors({ error: message(e) }));
    return () => { live = false; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [vendorReads]);

  // The agent's checks, on open and on Try again.
  useEffect(() => {
    let live = true;
    read({ action: 'agentValidate', body: definition }).then((answer) => {
      if (!live) return;
      setValidation(isObject(answer) && typeof answer.valid === 'boolean'
        ? { valid: answer.valid, ...(typeof answer.problem === 'string' ? { problem: answer.problem } : {}) }
        : { error: 'the answer holds no verdict' });
    }, (e) => live && setValidation({ error: message(e) }));
    return () => { live = false; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [checks]);

  // The preview for the prompt and vendor, read again shortly after they change.
  useEffect(() => {
    if (!vendor || run) return;
    const asked = key;
    const timer = setTimeout(() => {
      read({ action: 'agentPreview', id, vendor, prompt }).then(
        (value) => { if (latestKey.current === asked) setPreview({ key: asked, value }); },
        (e) => { if (latestKey.current === asked) setPreview({ key: asked, error: message(e) }); },
      );
    }, 400);
    return () => clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, run, previewReads]);

  // The started run, read until it is over or the dialog closes.
  useEffect(() => {
    if (!run || run.over) return;
    let live = true;
    const timer = setTimeout(() => {
      read({ action: 'run', id: run.id }).then((answer) => {
        if (!live) return;
        const next = runStateText(isObject(answer) ? answer.run : null);
        if (next) { setRun(next); setRunError(null); } else setRunError('the answer holds no run');
        setReads((n) => n + 1);
      }, (e) => {
        if (!live) return;
        setRunError(message(e));
        setReads((n) => n + 1);
      });
    }, 1000);
    return () => { live = false; clearTimeout(timer); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [run, reads]);

  const problem = run ? null : startProblem({ validation, vendors, vendor, preview, key, accepted });
  const unaccepted = preview && preview.key === key && 'value' in preview ? unacceptedLabels(preview.value) ?? [] : [];
  const start = () => void starting.run(async () => {
    if (problem || !vendor) return;
    setRefusal(null);
    try {
      const answer = await read(runStartArgs(id, prompt, vendor, accepted && unaccepted.length > 0));
      const started = runStateText(answer);
      if (!started) throw new Error('The answer holds no run');
      setRun(started);
      store.invalidate([TOOL]);
    } catch (e) {
      setRefusal(message(e));
    }
  });

  // While Run is in flight the dialog stays open, as ConfirmDialog does: closed and
  // opened again, a second run could be started before the first one is known (review 08-3).
  const close = starting.busy ? () => {} : onClose;

  return (
    <Dialog variant="drawer" title={`Run ${id}`} subtitle="What a run of this agent gets, for this prompt and vendor, before it starts." onClose={close}
      footer={
        <div className="admin-actions admin-actions--end">
          <button type="button" className="btn btn-subtle" onClick={onClose} disabled={starting.busy}>{run ? 'Done' : 'Cancel'}</button>
          {!run && (
            <button type="button" className="btn" disabled={problem !== null || starting.busy} aria-busy={starting.busy}
              aria-describedby={problem ? 'run-problem' : undefined} onClick={start}>{starting.busy ? 'Run…' : 'Run'}</button>
          )}
        </div>
      }>
      <div className="drawer-editor run-dialog">
        {run ? (
          <section aria-label="The started run" className="run-dialog-state">
            <p role="status">Run <span className="mono">{run.id}</span> is <strong data-testid="run-state">{run.state}</strong>.</p>
            {!run.over && <p className="hint">Its state is read again every second while this dialog is open; the Run tab shows it too.</p>}
            {runError && <p className="orch-error" role="alert">The run could not be read again: {runError}</p>}
          </section>
        ) : (
          <>
            <label className="admin-field">
              <span className="admin-field-label">Prompt</span>
              <textarea className="drawer-textarea" value={prompt} onChange={(e) => setPrompt(e.target.value)} autoFocus />
              <span className="admin-field-hint">What this run is asked to do, after the agent's instructions. Empty is allowed.</span>
            </label>
            <div className="admin-field">
              {vendors !== null && !('error' in vendors) && vendors.options.length > 0
                ? <label htmlFor="run-vendor">Vendor</label>
                : <span className="admin-field-label">Vendor</span>}
              {vendors === null ? <Skeleton lines={1} />
                : 'error' in vendors ? (
                  <div className="orch-error" role="alert">
                    <p>The vendors could not be read: {vendors.error}</p>
                    <button type="button" className="btn btn-secondary btn-sm" onClick={() => { setVendors(null); setVendorReads((n) => n + 1); }}>Try again</button>
                  </div>
                )
                : vendors.options.length === 0 ? <p className="orch-error" role="alert">No vendor can run on this machine.</p>
                : (
                  <select id="run-vendor" className="settings-input" value={vendor ?? ''} onChange={(e) => { setVendor(e.target.value); setAccepted(false); }}>
                    {vendors.options.map((name) => <option key={name} value={name}>{name}</option>)}
                  </select>
                )}
              <span className="admin-field-hint">Only vendors that can run here are offered.</span>
            </div>
            {validation && 'error' in validation && (
              <div className="orch-error" role="alert">
                <strong>The agent could not be checked</strong>
                <p>{validation.error}</p>
                <button type="button" className="btn btn-secondary btn-sm" onClick={() => { setValidation(null); setChecks((n) => n + 1); }}>Try again</button>
              </div>
            )}
            {validation && 'valid' in validation && !validation.valid && (
              <div className="orch-error" role="alert"><strong>The agent is not valid</strong><p>{validation.problem}</p></div>
            )}
            <section aria-label="Preview for this prompt" className="run-dialog-preview">
              <h3>Preview for this prompt</h3>
              {/* Only the preview of this prompt and vendor is shown (review 08-1). */}
              {/* Without a vendor no preview is read: said so, never left loading (review 08-3). */}
              {!vendor
                ? <p className="hint" role="status">{vendors === null ? 'Reading the vendors…' : 'There is no preview without a vendor that can run here.'}</p>
                : preview === null || preview.key !== key
                ? <p className="hint" role="status">Reading the preview for this prompt…</p>
                : 'error' in preview
                  ? (
                    <div className="orch-error" role="alert">
                      <p>The preview could not be read: {preview.error}</p>
                      <button type="button" className="btn btn-secondary btn-sm" onClick={() => { setPreview(null); setPreviewReads((n) => n + 1); }}>Try again</button>
                    </div>
                  )
                  : isObject(preview.value) ? <PreviewView preview={preview.value} /> : <p className="orch-error" role="alert">The answer holds no preview.</p>}
            </section>
            {unaccepted.length > 0 && (
              <label className="toggle-line run-dialog-accept">
                <input type="checkbox" checked={accepted} onChange={(e) => setAccepted(e.target.checked)} />
                <span>Run although {unaccepted.join(', ')} {unaccepted.length === 1 ? 'is' : 'are'} not enforced on {vendor}. Operator only; it is audited.</span>
              </label>
            )}
            {problem && <p id="run-problem" className="admin-field-hint" role="note">{problem}</p>}
            {refusal && <div className="orch-error" role="alert"><strong>The run was refused</strong><p>{refusal}</p></div>}
          </>
        )}
      </div>
    </Dialog>
  );
}
