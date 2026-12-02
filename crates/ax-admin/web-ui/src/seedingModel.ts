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
