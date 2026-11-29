// Specs and plans as `ax_specs` returns them, and a line diff between two
// revisions. Fields are checked one by one; nothing is trusted to be there.

type Fields = Record<string, unknown>;
const fields = (v: unknown): Fields => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Fields) : {});
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
const str = (v: unknown): string => (typeof v === 'string' ? v : '');

export interface PlanSummary {
  id: string;
  title: string;
  latestVersion: number;
  latestStatus: string;
}

export interface SpecSummary {
  id: string;
  title: string;
  path: string;
  kind: string;
  approvedVersion: number | null;
  latestVersion: number;
  latestStatus: string;
  latestSource: string;
  revisionCount: number;
  updatedAt: number;
  plans: PlanSummary[];
}

export type SpecState = 'approved' | 'changed' | 'draft';

/** Approved and current; approved but a newer draft waits; never approved. */
export function specState(spec: SpecSummary): SpecState {
  if (spec.approvedVersion === null) return 'draft';
  return spec.approvedVersion >= spec.latestVersion ? 'approved' : 'changed';
}

/** `ax_specs list`: newest first. */
export function specsFrom(structured: unknown): SpecSummary[] | null {
  const list = fields(structured).specs;
  if (!Array.isArray(list)) return null;
  return list
    .map((row): SpecSummary | null => {
      const f = fields(row);
      const id = str(f.id);
      if (!id) return null;
      const plans = Array.isArray(f.plans)
        ? f.plans
          .map((p) => fields(p))
          .filter((p) => str(p.id))
          .map((p) => ({ id: str(p.id), title: str(p.title) || str(p.id), latestVersion: num(p.latestVersion) ?? 0, latestStatus: str(p.latestStatus) }))
        : [];
      return {
        id,
        title: str(f.title) || id,
        path: str(f.path),
        kind: str(f.kind) || 'spec',
        approvedVersion: num(f.approvedVersion),
        latestVersion: num(f.latestVersion) ?? 0,
        latestStatus: str(f.latestStatus),
        latestSource: str(f.latestSource),
        revisionCount: num(f.revisionCount) ?? 0,
        updatedAt: num(f.updatedAt) ?? 0,
        plans,
      };
    })
    .filter((s): s is SpecSummary => s !== null)
    .sort((a, b) => b.updatedAt - a.updatedAt || a.id.localeCompare(b.id));
}

export interface Revision {
  version: number;
  status: string;
  source: string;
  body: string;
  hash: string;
  basedOn: number | null;
  createdAt: number;
}

/** `ax_specs get` / `plan`: oldest first. */
export function revisionsFrom(structured: unknown): Revision[] {
  const list = fields(structured).revisions;
  if (!Array.isArray(list)) return [];
  return list
    .map((row) => {
      const f = fields(row);
      return {
        version: num(f.version) ?? 0,
        status: str(f.status),
        source: str(f.source),
        body: str(f.body),
        hash: str(f.hash),
        basedOn: num(f.basedOn),
        createdAt: num(f.createdAt) ?? 0,
      };
    })
    .filter((r) => r.version > 0)
    .sort((a, b) => a.version - b.version);
}

/** Seconds or milliseconds since the epoch, as milliseconds. */
export function toMs(at: number): number {
  return at > 0 && at < 10_000_000_000 ? at * 1000 : at;
}

export interface DiffLine {
  kind: 'same' | 'add' | 'del';
  text: string;
}

/** A line diff (longest common subsequence). Large inputs fall back to whole blocks. */
export function lineDiff(before: string, after: string): DiffLine[] {
  const a = before.split('\n');
  const b = after.split('\n');
  if (a.length * b.length > 4_000_000) {
    return [...a.map((text) => ({ kind: 'del' as const, text })), ...b.map((text) => ({ kind: 'add' as const, text }))];
  }
  const width = b.length + 1;
  const table = new Uint32Array((a.length + 1) * width);
  for (let i = a.length - 1; i >= 0; i--) {
    for (let j = b.length - 1; j >= 0; j--) {
      table[i * width + j] = a[i] === b[j] ? (table[(i + 1) * width + j + 1] ?? 0) + 1 : Math.max(table[(i + 1) * width + j] ?? 0, table[i * width + j + 1] ?? 0);
    }
  }
  const out: DiffLine[] = [];
  let i = 0;
  let j = 0;
  while (i < a.length && j < b.length) {
    if (a[i] === b[j]) { out.push({ kind: 'same', text: a[i] ?? '' }); i++; j++; }
    else if ((table[(i + 1) * width + j] ?? 0) >= (table[i * width + j + 1] ?? 0)) { out.push({ kind: 'del', text: a[i] ?? '' }); i++; }
    else { out.push({ kind: 'add', text: b[j] ?? '' }); j++; }
  }
  while (i < a.length) out.push({ kind: 'del', text: a[i++] ?? '' });
  while (j < b.length) out.push({ kind: 'add', text: b[j++] ?? '' });
  return out;
}

export function diffCounts(lines: readonly DiffLine[]): { added: number; removed: number } {
  let added = 0;
  let removed = 0;
  for (const line of lines) {
    if (line.kind === 'add') added++;
    else if (line.kind === 'del') removed++;
  }
  return { added, removed };
}

// ---------- Plans nested under their spec (docs/specs/admin-nested-plans/SPEC.md) ----------

export interface SpecSelection {
  spec: SpecSummary | null;
  plan: PlanSummary | null;
}

export type SpecRow =
  /** `locked`: the filter found this spec through its plans and holds it open. */
  | { kind: 'spec'; spec: SpecSummary; expanded: boolean; locked: boolean }
  | { kind: 'plan'; spec: SpecSummary; plan: PlanSummary };

export interface SpecRowOptions {
  needle: string;
  state: 'all' | SpecState;
  /** Spec ids the person collapsed. */
  collapsed: readonly string[];
  /** The spec whose plan is open; it is shown expanded whatever `collapsed` says. */
  openPlanSpecId: string | null;
}

const PLAN_PART = '/plan/';

/** The page item of a plan: its spec id, "/plan/", its own id. */
export function planItem(specId: string, planId: string): string {
  return `${specId}${PLAN_PART}${planId}`;
}

/** The spec, or the spec and plan, a page item names. */
export function selectionFrom(item: string | null, specs: readonly SpecSummary[]): SpecSelection {
  if (!item) return { spec: null, plan: null };
  const exact = specs.find((s) => s.id === item);
  if (exact) return { spec: exact, plan: null };
  for (const spec of specs) {
    const prefix = `${spec.id}${PLAN_PART}`;
    if (!item.startsWith(prefix)) continue;
    const plan = spec.plans.find((p) => p.id === item.slice(prefix.length));
    if (plan) return { spec, plan };
  }
  return { spec: null, plan: null };
}

/** The list as rows: each spec, followed by its plans while it is expanded. */
export function specRows(specs: readonly SpecSummary[], options: SpecRowOptions): SpecRow[] {
  const needle = options.needle.trim().toLowerCase();
  const rows: SpecRow[] = [];
  for (const spec of specs) {
    if (options.state !== 'all' && specState(spec) !== options.state) continue;
    const specMatches = !needle || `${spec.id} ${spec.title} ${spec.path}`.toLowerCase().includes(needle);
    const plans = specMatches ? spec.plans : spec.plans.filter((p) => `${p.id} ${p.title}`.toLowerCase().includes(needle));
    if (!specMatches && plans.length === 0) continue;
    const open = !specMatches || options.openPlanSpecId === spec.id || !options.collapsed.includes(spec.id);
    const expanded = plans.length > 0 && open;
    rows.push({ kind: 'spec', spec, expanded, locked: !specMatches });
    if (expanded) for (const plan of plans) rows.push({ kind: 'plan', spec, plan });
  }
  return rows;
}
