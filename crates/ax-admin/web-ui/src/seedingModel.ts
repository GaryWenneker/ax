// What the Skills & rules section of Settings knows without React: how an
// `ax_seeding` answer reads, what a draft selection asks the server for, and
// how a plan is put in words. The server decides; this only reads and asks.

export type Kind = 'rule' | 'skill';
export type Activation = 'enabled' | 'disabled' | 'available';
export type ProfileId = 'clean' | 'recommended' | 'full' | 'custom' | 'existing';

export interface SeedingRow {
  /** `rule:<id>` or `skill:<name>`. */
  key: string;
  kind: Kind;
  id: string;
  description: string;
  category: string;
  /** Bundled version (`seedVersion`). */
  version: string;
  /** Where the bundled item comes from: template, bundle, architecture-seed, machine. */
  origin: string;
  requires: string[];
  requiredBy: string[];
  recommended: boolean;
  state: Activation;
  modified: boolean;
  missing: boolean;
  conflict: boolean;
  isNew: boolean;
}

export interface SeedingStatus {
  scope: string;
  profile: string;
  rows: SeedingRow[];
}

export interface Blocked {
  key: string;
  reason: string;
}

export interface SeedingPlan {
  profile: string;
  activate: string[];
  deactivate: string[];
  addedDependencies: string[];
  cascaded: string[];
  blocked: Blocked[];
  enabledAfter: string[];
}

export interface PlanAnswer {
  plan: SeedingPlan;
  applied: boolean;
  unknown: string[];
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string => (typeof v === 'string' ? v : '');
const strings = (v: unknown): string[] => (Array.isArray(v) ? v.filter((s): s is string => typeof s === 'string') : []);

const ACTIVATIONS: readonly Activation[] = ['enabled', 'disabled', 'available'];

/** Reads an `ax_seeding` list answer. `null` when it is not one. */
export function parseStatus(raw: unknown): SeedingStatus | null {
  if (!isRecord(raw) || !Array.isArray(raw.components)) return null;
  const rows = raw.components
    .filter(isRecord)
    .filter((c) => text(c.key) && (c.kind === 'rule' || c.kind === 'skill'))
    .map((c): SeedingRow => ({
      key: text(c.key),
      kind: c.kind as Kind,
      id: text(c.id),
      description: text(c.description),
      category: text(c.category) || 'general',
      version: text(c.version),
      origin: text(c.origin),
      requires: strings(c.requires),
      requiredBy: strings(c.requiredBy),
      recommended: c.recommended === true,
      state: ACTIVATIONS.includes(c.state as Activation) ? (c.state as Activation) : 'available',
      modified: c.modified === true,
      missing: c.missing === true,
      conflict: c.conflict === true,
      isNew: c.new === true,
    }));
  return { scope: text(raw.scope) || 'project', profile: text(raw.profile) || 'clean', rows: sortRows(rows) };
}

/** Rules before skills, then by category and id. */
export function sortRows(rows: readonly SeedingRow[]): SeedingRow[] {
  return [...rows].sort((a, b) =>
    a.kind.localeCompare(b.kind) || a.category.localeCompare(b.category) || a.id.localeCompare(b.id));
}

/** Reads a plan/apply/import answer. `null` when it is not one. */
export function parsePlan(raw: unknown): PlanAnswer | null {
  if (!isRecord(raw) || !isRecord(raw.plan)) return null;
  const p = raw.plan;
  return {
    plan: {
      profile: text(p.profile),
      activate: strings(p.activate),
      deactivate: strings(p.deactivate),
      addedDependencies: strings(p.addedDependencies),
      cascaded: strings(p.cascaded),
      blocked: Array.isArray(p.blocked)
        ? p.blocked.filter(isRecord).map((b) => ({ key: text(b.key), reason: text(b.reason) }))
        : [],
      enabledAfter: strings(p.enabledAfter),
    },
    applied: raw.applied === true,
    unknown: strings(raw.unknown),
  };
}

/** The keys enabled now. */
export function enabledKeys(rows: readonly SeedingRow[]): Set<string> {
  return new Set(rows.filter((r) => r.state === 'enabled').map((r) => r.key));
}

/** The keys a profile stands for, as the server computes them. */
export function profileKeys(rows: readonly SeedingRow[], profile: ProfileId): Set<string> {
  switch (profile) {
    case 'clean': return new Set();
    case 'recommended': return new Set(rows.filter((r) => r.recommended).map((r) => r.key));
    case 'full': return new Set(rows.map((r) => r.key));
    default: return enabledKeys(rows);
  }
}

/** The keys a draft switches on and off compared to now. */
export function draftChanges(rows: readonly SeedingRow[], draft: ReadonlySet<string>): { on: string[]; off: string[] } {
  const now = enabledKeys(rows);
  return {
    on: [...draft].filter((k) => !now.has(k)).sort(),
    off: [...now].filter((k) => !draft.has(k)).sort(),
  };
}

/** Rows whose id, description or category contain `query` (case-insensitive). */
export function filterRows(rows: readonly SeedingRow[], query: string, kind?: Kind): SeedingRow[] {
  const q = query.trim().toLowerCase();
  return rows.filter((r) => (!kind || r.kind === kind)
    && (!q || r.id.toLowerCase().includes(q) || r.description.toLowerCase().includes(q) || r.category.toLowerCase().includes(q)));
}

/** Rows grouped under "Rules · <category>" / "Skills · <category>", in order. */
export function groupRows(rows: readonly SeedingRow[]): { label: string; rows: SeedingRow[] }[] {
  const groups: { label: string; rows: SeedingRow[] }[] = [];
  for (const row of sortRows(rows)) {
    const label = `${row.kind === 'rule' ? 'Rules' : 'Skills'} · ${row.category}`;
    const last = groups[groups.length - 1];
    if (last && last.label === label) last.rows.push(row);
    else groups.push({ label, rows: [row] });
  }
  return groups;
}

/**
 * The `ax_seeding` arguments for a draft: a named profile when the draft is
 * exactly that profile, otherwise the exact set. Dependencies are added, so
 * a choice that needs another item never blocks.
 */
export function requestFor(rows: readonly SeedingRow[], draft: ReadonlySet<string>): Record<string, unknown> {
  for (const profile of ['clean', 'recommended', 'full'] as const) {
    const keys = profileKeys(rows, profile);
    if (keys.size === draft.size && [...draft].every((k) => keys.has(k))) {
      return { profile, withDeps: true };
    }
  }
  return { select: [...draft].sort(), withDeps: true };
}

/** "2 of 6 on" for a group in the draft. */
export function groupCount(rows: readonly SeedingRow[], draft: ReadonlySet<string>): string {
  return `${rows.filter((r) => draft.has(r.key)).length} of ${rows.length} on`;
}

/** The draft with every row of a group on, or off when all are on already. */
export function toggleGroup(rows: readonly SeedingRow[], draft: ReadonlySet<string>): Set<string> {
  const next = new Set(draft);
  const allOn = rows.every((r) => next.has(r.key));
  for (const r of rows) {
    if (allOn) next.delete(r.key); else next.add(r.key);
  }
  return next;
}

const ORIGINS: Record<string, string> = {
  template: 'ax template', bundle: 'skill bundle', 'architecture-seed': 'architecture seed', machine: 'machine',
};

/** A readable origin and version: "ax template · v3". */
export function originLabel(row: SeedingRow): string {
  const origin = ORIGINS[row.origin] ?? row.origin;
  return [origin, row.version ? `v${row.version}` : ''].filter(Boolean).join(' · ');
}

export function hasChanges(plan: SeedingPlan): boolean {
  return plan.activate.length + plan.deactivate.length + plan.cascaded.length > 0;
}

/** One sentence per part of a plan, for the confirmation. */
export function planLines(plan: SeedingPlan, rows: readonly SeedingRow[]): string[] {
  const name = (key: string) => rows.find((r) => r.key === key)?.id ?? key;
  const list = (keys: readonly string[]) => keys.map(name).join(', ');
  const lines: string[] = [];
  if (plan.blocked.length > 0) {
    lines.push(...plan.blocked.map((b) => `${name(b.key)} cannot change: ${b.reason}.`));
    return lines;
  }
  const added = new Set(plan.addedDependencies);
  const asked = plan.activate.filter((k) => !added.has(k));
  if (asked.length > 0) lines.push(`Switch on ${list(asked)}.`);
  if (plan.addedDependencies.length > 0) lines.push(`Also switch on ${list(plan.addedDependencies)}, which your choice needs.`);
  if (plan.deactivate.length > 0) lines.push(`Switch off ${list(plan.deactivate)}.`);
  if (plan.cascaded.length > 0) lines.push(`Also switch off ${list(plan.cascaded)}, which needs what you switched off.`);
  if (plan.deactivate.length + plan.cascaded.length > 0) {
    const modified = [...plan.deactivate, ...plan.cascaded].filter((k) => rows.find((r) => r.key === k)?.modified);
    lines.push(modified.length > 0
      ? `Your changes to ${list(modified)} are kept in .ax/policy-inactive/ and come back when you switch it on again.`
      : 'Files ax wrote are removed; they are written again when you switch them on.');
  }
  if (lines.length === 0) lines.push('Nothing changes.');
  return lines;
}

/** A one-line summary for the section head. */
export function statusSummary(status: SeedingStatus): string {
  const count = (kind: Kind) => {
    const all = status.rows.filter((r) => r.kind === kind);
    return `${all.filter((r) => r.state === 'enabled').length} of ${all.length} ${kind}s`;
  };
  return `Profile ${status.profile}: ${count('rule')} and ${count('skill')} enabled.`;
}

/** A short state label for a row. */
export function stateLabel(row: SeedingRow): string {
  if (row.state === 'enabled' && row.missing) return 'enabled, file deleted';
  if (row.conflict) return 'your own file';
  if (row.state === 'disabled' && row.modified) return 'off, your changes kept';
  return row.state === 'available' ? 'not selected' : row.state === 'enabled' ? 'on' : 'off';
}

// Agent instruction files (P13 decision 2): `ax_seeding` `instructions` checks
// them like `ax policy sync`, `repair` fixes what it may like
// `ax policy sync --fix`, and never forces an edited block or file.

/** The transports the server reports for an `ax_seeding` action, in this order. */
export type TransportId = 'mcp' | 'cli' | 'rest';
export const TRANSPORTS: readonly { id: TransportId; label: string }[] = [
  { id: 'mcp', label: 'MCP' },
  { id: 'cli', label: 'CLI' },
  { id: 'rest', label: 'REST' },
];

/** One agent instruction file the project selected, as the server checked it. */
export interface InstructionSurface {
  label: string;
  /** Relative to the project; `null` when the file is not inside it. */
  path: string | null;
  ok: boolean;
  issues: string[];
  optional: boolean;
  /** The file lies outside the project: ax never writes it. */
  outside: boolean;
}

/** The state of the action on one transport, from discovery (`ax_capabilities`). */
export interface TransportState {
  id: TransportId;
  label: string;
  /** `available`, `disabled`, `unsupported`, `deferred`, `unavailable` or `prohibited`; `unknown` when not reported. */
  state: string;
  reason: string;
  /** The CLI command or REST route that reaches it, when there is one. */
  via: string;
}

export interface InstructionsAnswer {
  action: 'instructions' | 'repair';
  text: string;
  ok: boolean;
  failCount: number;
  surfaces: InstructionSurface[];
  transports: TransportState[];
  /** After a repair: the files it wrote. */
  fixed: string[];
  /** After a repair: the files it left as they are, each `<path> (<reason>)`. */
  kept: string[];
  /** Always false: the repair never forces. */
  forced: boolean;
}

/** The issue of a file that does not exist. */
const MISSING = 'missing';
/** The issue of an unchanged ax block that is older than this Ax's text. */
const DRIFTS = 'bootstrap content drifts from embedded template';

function parseTransports(raw: unknown): TransportState[] {
  const all: Record<string, unknown> = isRecord(raw) ? raw : {};
  return TRANSPORTS.map(({ id, label }) => {
    const entry = all[id];
    if (typeof entry === 'string') return { id, label, state: entry, reason: '', via: '' };
    if (!isRecord(entry)) return { id, label, state: 'unknown', reason: '', via: '' };
    return { id, label, state: text(entry.state) || 'unknown', reason: text(entry.reason), via: text(entry.command) || text(entry.route) };
  });
}

/** Reads an `ax_seeding` `instructions` or `repair` answer. `null` when it is not one. */
export function parseInstructions(raw: unknown): InstructionsAnswer | null {
  if (!isRecord(raw) || !Array.isArray(raw.surfaces)) return null;
  const action = raw.action;
  if (action !== 'instructions' && action !== 'repair') return null;
  const surfaces = raw.surfaces
    .filter(isRecord)
    .filter((s) => text(s.label))
    .map((s): InstructionSurface => ({
      label: text(s.label),
      path: typeof s.path === 'string' && s.path ? s.path : null,
      ok: s.ok === true,
      issues: strings(s.issues),
      optional: s.optional === true,
      outside: s.outside === true,
    }));
  return {
    action,
    text: text(raw.text),
    ok: raw.ok === true,
    failCount: typeof raw.failCount === 'number' ? raw.failCount : surfaces.filter((s) => !s.ok && !s.optional).length,
    surfaces,
    transports: parseTransports(raw.transports),
    fixed: strings(raw.fixed),
    kept: strings(raw.kept),
    // Shown as the server says; the UI never asks for a forced repair.
    forced: raw.forced === true,
  };
}

/** What a repair does with one surface, read from the check. */
export type SurfaceFate = 'current' | 'create' | 'update' | 'kept-edited' | 'outside';

/**
 * What the repair (`sync_ide_bootstrap` with fix, never force) does with a
 * surface: a missing file is created, an unchanged older ax block is updated,
 * a file outside the project is never written, and any other failing file has
 * a block or file you edited, which is kept and still reported.
 */
export function surfaceFate(surface: InstructionSurface): SurfaceFate {
  if (surface.ok) return 'current';
  if (surface.outside) return 'outside';
  if (surface.issues.includes(MISSING)) return 'create';
  if (surface.issues.includes(DRIFTS)) return 'update';
  return 'kept-edited';
}

/** A short state label for a surface. */
export function surfaceLabel(surface: InstructionSurface): string {
  switch (surfaceFate(surface)) {
    case 'current': return 'current';
    case 'create': return 'missing';
    case 'update': return 'out of date';
    case 'kept-edited': return 'edited, needs attention';
    case 'outside': return 'outside the project';
  }
}

export interface RepairPlan {
  create: string[];
  update: string[];
  /** Edited blocks or files the repair leaves as they are, with why. */
  notForced: { label: string; why: string }[];
}

/** What a repair would do, from an `instructions` answer. */
export function repairPlan(answer: InstructionsAnswer): RepairPlan {
  const plan: RepairPlan = { create: [], update: [], notForced: [] };
  for (const surface of answer.surfaces) {
    const name = surface.path ?? surface.label;
    switch (surfaceFate(surface)) {
      case 'create': plan.create.push(name); break;
      case 'update': plan.update.push(name); break;
      case 'kept-edited':
        plan.notForced.push({ label: name, why: `you edited it: ${surface.issues.join('; ') || 'changed by hand'}` });
        break;
      case 'outside':
        plan.notForced.push({ label: name, why: 'it lies outside the project' });
        break;
      case 'current': break;
    }
  }
  return plan;
}

/** True when a repair would write something. */
export function repairHasWork(plan: RepairPlan): boolean {
  return plan.create.length + plan.update.length > 0;
}

/** What repair covers, said wherever repair is offered. */
export const REPAIR_SCOPE =
  'Repair covers the IDE bootstrap only: the agent instruction files of this project. ax policy sync --fix on the machine also refreshes the .agents templates.';

/** How to replace edited ax blocks anyway: on the machine, by a person. */
export const FORCE_HINT = 'To replace edited ax blocks anyway, run ax policy sync --fix --force-ide on the machine.';

/** One sentence per part of a repair plan, for the confirmation. Blocks it will not force come last. */
export function repairLines(plan: RepairPlan): string[] {
  const lines: string[] = [];
  if (plan.create.length > 0) lines.push(`Create ${plan.create.join(', ')}.`);
  if (plan.update.length > 0) lines.push(`Update the ax block in ${plan.update.join(', ')}.`);
  if (lines.length === 0) lines.push('Nothing to create or update.');
  if (plan.notForced.length > 0) {
    lines.push(`Not forced, left as they are: ${plan.notForced.map((n) => `${n.label} (${n.why})`).join(', ')}.`);
    lines.push(FORCE_HINT);
  }
  return lines;
}

/** One sentence per part of a repair answer, for the result. */
export function repairResultLines(answer: InstructionsAnswer): string[] {
  const lines: string[] = [answer.fixed.length > 0 ? `Wrote ${answer.fixed.join(', ')}.` : 'No file was written.'];
  if (answer.kept.length > 0) lines.push(`Kept as they are: ${answer.kept.join(', ')}.`);
  const left = answer.surfaces.filter((s) => !s.ok && !s.optional).length;
  if (left > 0) lines.push(`${left} file${left === 1 ? '' : 's'} still need${left === 1 ? 's' : ''} attention.`);
  return lines;
}

/**
 * True when a refusal only says the server has no `instructions` action (an
 * older Ax): the section is left out instead of shown as an error.
 */
export function instructionsUnsupported(message: string | null): boolean {
  return message !== null && /unknown action '?instructions'?|'?instructions'? is not (one of|a valid|an allowed)/i.test(message);
}

/** "Available" / "Prohibited: <reason>" for one transport. */
export function transportLabel(t: TransportState): string {
  const state = t.state.charAt(0).toUpperCase() + t.state.slice(1);
  return t.reason && t.state !== 'available' ? `${state}: ${t.reason}` : state;
}
