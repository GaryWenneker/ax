// The run dialog of an agent (agent-orchestration-overhaul SPEC-08 U9, scenarios 4
// and 9): a vendor among the runnable ones, the preview for the prompt, Start
// refused with the reason until the checks allow it, and the started run's state.
import { controlsFrom, runnableVendors, type VendorReadiness } from './agentEditorModel.ts';

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** The vendors a run can use here, and the one chosen first: the agent's own when it can run. */
export function vendorChoice(rows: readonly VendorReadiness[], agentVendor: string | null): { options: string[]; chosen: string | null } {
  const options = runnableVendors(rows);
  const chosen = agentVendor && options.includes(agentVendor) ? agentVendor : options[0] ?? null;
  return { options, chosen };
}

/** The labels of the controls a run would be refused on unless accepted; null when the answer does not say. */
export function unacceptedLabels(preview: unknown): string[] | null {
  if (!isObject(preview) || !isObject(preview.readiness) || !Array.isArray(preview.readiness.unaccepted)) return null;
  const rows = controlsFrom(preview.controls) ?? [];
  return preview.readiness.unaccepted.map((key) => rows.find((row) => row.key === key)?.label ?? String(key));
}

/** A validation answer, or why there is none. */
export type Validation = { valid: boolean; problem?: string } | { error: string };
/** A preview the dialog holds, with the prompt and vendor it was asked for as `key`. */
export type HeldPreview = { key: string; value: unknown } | { key: string; error: string };

const and = (labels: readonly string[]): string =>
  labels.length <= 1 ? labels.join('') : `${labels.slice(0, -1).join(', ')} and ${labels[labels.length - 1]}`;

/** The vendors read: the runnable ones, why the read failed, or null while it runs. */
export type HeldVendors = { options: readonly string[] } | { error: string } | null;

/** Why Start cannot be pressed now; null when it can. The server checks again. */
export function startProblem(input: {
  validation: Validation | null;
  /** A failed read is said as one, never as "no vendor can run" (review 08-3). */
  vendors: HeldVendors;
  vendor: string | null;
  preview: HeldPreview | null;
  /** The prompt and vendor now in the dialog. */
  key: string;
  accepted: boolean;
}): string | null {
  const { validation, vendors, vendor, preview, key, accepted } = input;
  if (validation === null) return 'Checking the agent…';
  if ('error' in validation) return `The agent could not be checked: ${validation.error}`;
  if (!validation.valid) return `The agent is not valid: ${validation.problem ?? 'no reason given'}`;
  if (vendors === null) return 'Reading the vendors…';
  if ('error' in vendors) return `The vendors could not be read: ${vendors.error}`;
  if (!vendor) return 'No vendor can run here';
  if (preview === null || preview.key !== key) return 'Reading the preview for this prompt…';
  if ('error' in preview) return `The preview could not be read: ${preview.error}`;
  const readiness = isObject(preview.value) && isObject(preview.value.readiness) ? preview.value.readiness : {};
  const blockers = Array.isArray(readiness.blockers) ? readiness.blockers.map(String) : [];
  if (readiness.runnable !== true) return `It cannot run: ${blockers.join('; ') || 'no reason given'}`;
  const unaccepted = unacceptedLabels(preview.value);
  if (unaccepted === null) return 'The preview does not say which controls are enforced';
  if (unaccepted.length > 0 && !accepted) return `Accept that ${and(unaccepted)} are not enforced, or give the agent grants for them`;
  return null;
}

export function runStartArgs(id: string, prompt: string, vendor: string, accept: boolean): Record<string, unknown> {
  return { action: 'runStart', id, prompt, vendor, ...(accept ? { acceptUnenforced: true } : {}) };
}

const OVER = new Set(['completed', 'failed', 'cancelled', 'timed_out', 'budget_exceeded', 'skipped', 'interrupted', 'unknown_outcome']);

/** A started run's state as the dialog says it, and whether it is over; null when the answer is no run. */
export function runStateText(run: unknown): { id: string; state: string; over: boolean } | null {
  if (!isObject(run) || typeof run.id !== 'string' || typeof run.state !== 'string') return null;
  return { id: run.id, state: run.state.replace(/_/g, ' '), over: OVER.has(run.state) };
}

/** A turn or timeout limit of a preview with its source ("agent" or "machine default"), as a run gets it (review 08-1). */
export function limitText(limits: Record<string, unknown>, key: 'maxTurns' | 'timeoutSecs', unit: string): string {
  const value = limits[key];
  if (typeof value !== 'number') return 'No limit set';
  const from = limits[key === 'maxTurns' ? 'maxTurnsFrom' : 'timeoutFrom'];
  return typeof from === 'string' && from ? `${value}${unit} (${from})` : `${value}${unit}`;
}
