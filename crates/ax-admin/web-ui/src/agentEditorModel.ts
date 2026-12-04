// What the structured agent editor shows from the server (agent-orchestration-overhaul
// SPEC-08 U3, U4, U5): the context pickers, the preview of the draft, each control
// with its enforcement for a vendor, and the readiness of each vendor.
import type { Draft } from './agentDraft';

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

const text = (value: unknown): string => (typeof value === 'string' ? value : '');

/** One control of `agentPreview`: whether the agent restricts it, and whether the runtime enforces that. */
export interface ControlRow {
  key: string;
  label: string;
  restricted: boolean;
  enforced: boolean;
  /** The matrix's label when the vendor applies it itself: "claimed, not verified". */
  claim: string | null;
}

export type Tone = 'ok' | 'warn' | 'muted';

/** What a control says (scenario 5). A restriction the runtime does not enforce is an instruction only. */
export function controlText(row: ControlRow): { text: string; tone: Tone } {
  if (!row.restricted) return { text: 'Not restricted', tone: 'muted' };
  if (!row.enforced) return { text: 'Cannot be enforced on this runtime: an instruction only', tone: 'warn' };
  if (row.claim) return { text: row.claim.charAt(0).toUpperCase() + row.claim.slice(1), tone: 'warn' };
  return { text: 'Enforced by the runtime', tone: 'ok' };
}

export function controlsFrom(value: unknown): ControlRow[] | null {
  if (!Array.isArray(value)) return null;
  const rows: ControlRow[] = [];
  for (const row of value) {
    if (!isObject(row) || typeof row.key !== 'string') return null;
    rows.push({ key: row.key, label: text(row.label) || row.key, restricted: row.restricted === true, enforced: row.enforced === true, claim: typeof row.claim === 'string' ? row.claim : null });
  }
  return rows;
}

/** One vendor's readiness (U5, Q8-4): authentication is never checked. */
export interface VendorReadiness {
  vendor: string;
  name: string;
  installed: boolean;
  version: string | null;
  runtime: boolean;
  runnable: boolean;
  matrixRuntime: string;
  verified: boolean;
}

/** The readiness rows of an `ax_orchestration vendors` answer; null when it holds none. */
export function readinessFrom(answer: unknown): VendorReadiness[] | null {
  if (!isObject(answer) || !Array.isArray(answer.readiness)) return null;
  const rows: VendorReadiness[] = [];
  for (const row of answer.readiness) {
    if (!isObject(row) || typeof row.vendor !== 'string') return null;
    rows.push({
      vendor: row.vendor,
      name: text(row.name) || row.vendor,
      installed: row.installed === true,
      version: typeof row.version === 'string' ? row.version : null,
      runtime: row.runtime === true,
      runnable: row.runnable === true,
      matrixRuntime: text(row.matrixRuntime) || 'not_verified',
      verified: row.verified === true,
    });
  }
  return rows;
}

export function readinessText(row: VendorReadiness): string {
  if (row.runnable) return `Runnable here; runtime ${row.verified ? 'verified' : 'not verified'}; authentication not checked`;
  if (!row.installed) return 'Not runnable: not installed';
  return 'Not runnable: installed, but ax has no runtime for it here';
}

/** The vendors a run may be started with (U5, U9). Others can still be stored. */
export function runnableVendors(rows: readonly VendorReadiness[]): string[] {
  return rows.filter((row) => row.runnable).map((row) => row.vendor);
}

export type ContextKind = 'skills' | 'rules' | 'specs' | 'plans' | 'memoryTags';

/** One item a context picker offers. `id` is what the frontmatter stores. */
export interface ContextItem {
  id: string;
  detail: string;
  /** project, global, or empty when the item has no scope. */
  scope: string;
  /** Said beside the item: off, draft, CRITICAL, always applies. */
  note: string;
  search: string;
}

/** The items of one picker from a `contextOptions` answer; null when the answer does not hold them. */
export function contextItems(options: unknown, kind: ContextKind): ContextItem[] | null {
  if (!isObject(options) || !Array.isArray(options[kind])) return null;
  const items: ContextItem[] = [];
  for (const entry of options[kind] as unknown[]) {
    if (!isObject(entry)) return null;
    const tags = Array.isArray(entry.tags) ? entry.tags.map(String) : [];
    const notes: string[] = [];
    if (kind === 'rules' && text(entry.level)) notes.push(text(entry.level));
    if (entry.alwaysApply === true) notes.push('always applies');
    if (entry.enabled === false) notes.push('off');
    if ((kind === 'rules' || kind === 'skills') && text(entry.status) && entry.status !== 'approved') notes.push(text(entry.status));
    let id = '';
    let detail = '';
    if (kind === 'skills') { id = text(entry.name); detail = text(entry.description); }
    else if (kind === 'rules') { id = text(entry.id); detail = tags.join(', '); }
    else if (kind === 'specs') { id = text(entry.id); detail = `${text(entry.title)}${text(entry.status) ? `, ${text(entry.status)}` : ''}`; }
    else if (kind === 'plans') { id = text(entry.id); detail = `${text(entry.title)} (${text(entry.spec)})`; }
    else { id = text(entry.tag); detail = `${Number(entry.count) || 0} ${Number(entry.count) === 1 ? 'memory' : 'memories'}`; }
    if (!id) return null;
    items.push({ id, detail, scope: text(entry.scope), note: notes.join(', '), search: [id, detail, ...tags].join(' ').toLowerCase() });
  }
  return items;
}

export function filterItems(items: readonly ContextItem[], filter: { query: string; scope: string }): ContextItem[] {
  const query = filter.query.trim().toLowerCase();
  return items.filter((item) => (filter.scope === 'all' || item.scope === filter.scope) && (query === '' || item.search.includes(query)));
}

interface LayerRef { kind?: unknown; id?: unknown }

function layerName(layer: LayerRef): string {
  if (layer.kind === 'vendorOverride') return 'the vendor override';
  if (layer.kind === 'projectOverride') return "this project's override";
  return text(layer.id);
}

/**
 * Each item of a list field the merged agent holds, and where it comes from:
 * set here (in this draft) or inherited from the other layers that set the
 * field (U3). An item set here is listed even when a later layer drops it.
 */
export function itemOrigins(field: string, own: readonly string[], resolved: unknown, origins: unknown): { id: string; origin: string }[] {
  const merged = isObject(resolved) && Array.isArray(resolved[field]) ? (resolved[field] as unknown[]).map(String) : [];
  const self = isObject(resolved) ? text(resolved.id) : '';
  const layers = isObject(origins) && Array.isArray(origins[field]) ? (origins[field] as LayerRef[]) : [];
  const others = [...new Set(layers.filter((layer) => !(layer.kind === 'agent' && layer.id === self)).map(layerName).filter(Boolean))];
  const from = others.length > 0 ? `inherited from ${others.join(', ')}` : 'inherited';
  const rows = merged.map((id) => ({ id, origin: own.includes(id) ? 'set here' : from }));
  for (const id of own) if (!merged.includes(id)) rows.push({ id, origin: 'set here' });
  return rows;
}

/** The `agentPreview` read of the draft as it would be saved (U4). */
export function previewArgs(draft: Draft, vendor: string, prompt: string): Record<string, unknown> {
  const args: Record<string, unknown> = { action: 'agentPreview', item: { frontmatter: draft.frontmatter, body: draft.body } };
  if (vendor) args.vendor = vendor;
  args.prompt = prompt;
  return args;
}

/** One schedule of an agent, as the Scheduling section lists it. */
export interface AgentSchedule { id: string; enabled: boolean }

/**
 * The schedules that run `agent`, from a `schedules` answer (SPEC-08 C2). An answer
 * without a list is null: a failed or unreadable read is never shown as no schedules (review 08-4).
 */
export function agentSchedules(answer: unknown, agent: string): AgentSchedule[] | null {
  if (!isObject(answer) || !Array.isArray(answer.schedules)) return null;
  return answer.schedules.flatMap((record): AgentSchedule[] => {
    if (!isObject(record) || !isObject(record.schedule)) return [];
    const { id, agent: owner } = record.schedule;
    return typeof id === 'string' && id !== '' && owner === agent ? [{ id, enabled: record.enabled === true }] : [];
  });
}

/** What the Scheduling section shows: a hint, or the agent's schedules. */
export type SchedulingState = 'unsaved' | 'off' | 'unavailable' | 'list';

/**
 * The schedules are read only for a saved agent, with the module on and `ax_orchestration`
 * offered to this key, as History reads its versions (review 08-5); otherwise a hint says why.
 */
export function schedulingState({ name, tool, module }: { name: string | null; tool: boolean; module: boolean }): SchedulingState {
  if (!name) return 'unsaved';
  if (!module) return 'off';
  if (!tool) return 'unavailable';
  return 'list';
}
