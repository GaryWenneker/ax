// What the Agents, Schedules, Workflows, Runs, Workers and Vendors pages know
// without React: how an `ax_orchestration` answer reads, and how rows sort.

export type Cell = string | number | null;
export type Row = Record<string, Cell>;

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string => (typeof v === 'string' ? v : '');
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
const list = (v: unknown): Record<string, unknown>[] => (Array.isArray(v) ? v.filter(isRecord) : []);

/** Sorts rows by one column. Empty cells go last in either direction. */
export function sortRows<T extends Row>(rows: readonly T[], column: string, descending: boolean): T[] {
  return [...rows].sort((a, b) => {
    const x = a[column] ?? null;
    const y = b[column] ?? null;
    if (x === null || y === null) return x === y ? 0 : x === null ? 1 : -1;
    const order = typeof x === 'number' && typeof y === 'number' ? x - y : String(x).localeCompare(String(y));
    return descending ? -order : order;
  });
}

/** A moment as local date and time, or a dash. */
export function when(ms: Cell): string {
  return typeof ms === 'number' && ms > 0 ? new Date(ms).toLocaleString() : '-';
}

/** A share between 0 and 1 as a percentage, or a dash when there is no run yet. */
export function percent(share: Cell): string {
  return typeof share === 'number' ? `${Math.round(share * 100)}%` : '-';
}

/** Money that is known. Unknown cost is said, never shown as zero. */
export function cost(usd: Cell, kind?: Cell): string {
  if (typeof usd !== 'number') return 'unknown';
  return `$${usd.toFixed(2)}${kind === 'reported' || !kind ? '' : ` (${kind})`}`;
}

export function agentRows(raw: unknown): Row[] {
  if (!isRecord(raw)) return [];
  return list(raw.agents).map((a) => ({
    id: text(a.id), name: text(a.name), scope: text(a.scope), vendor: text(a.vendor) || null, model: text(a.model) || null,
    status: text(a.status), schedules: num(a.schedules), lastRun: num(a.lastRun), nextRun: num(a.nextRun),
    successRate: num(a.successRate), knownCostUsd: num(a.knownCostUsd), version: num(a.version),
  }));
}

/** One line that says when a schedule fires. */
export function describeTrigger(trigger: unknown, timezone: string): string {
  if (!isRecord(trigger)) return 'unknown trigger';
  switch (text(trigger.kind)) {
    case 'cron': return `cron ${text(trigger.expression)} (${timezone})`;
    case 'interval': {
      const secs = num(trigger.everySecs) ?? 0;
      return secs % 3600 === 0 ? `every ${secs / 3600} h` : secs % 60 === 0 ? `every ${secs / 60} min` : `every ${secs} s`;
    }
    case 'once': return `once at ${when(num(trigger.at))}`;
    case 'startup': return 'when the scheduler starts';
    case 'manual': return 'only when triggered';
    case 'event': return `on event ${text(trigger.eventType)}`;
    default: return 'unknown trigger';
  }
}

export function scheduleRows(raw: unknown): Row[] {
  if (!isRecord(raw)) return [];
  return list(raw.schedules).map((record) => {
    const s = isRecord(record.schedule) ? record.schedule : {};
    return {
      id: text(s.id), agent: text(s.agent), trigger: describeTrigger(s.trigger, text(s.timezone) || 'UTC'),
      status: record.enabled === true ? 'active' : 'paused', overlap: text(s.overlap) || 'skip', missed: text(s.missed) || 'skip',
      nextRun: num(record.nextRunAt), lastRun: num(record.lastRunAt), version: num(record.version),
    };
  });
}

export function runRows(raw: unknown): Row[] {
  if (!isRecord(raw)) return [];
  return list(raw.runs).map((r) => ({
    id: text(r.id), agent: text(r.agentId), state: text(r.state), trigger: text(r.triggerKind), vendor: text(r.vendor) || null,
    attempt: num(r.attempt), created: num(r.createdAt), ended: num(r.endedAt),
    seconds: num(r.startedAt) !== null && num(r.endedAt) !== null ? Math.round(((num(r.endedAt) ?? 0) - (num(r.startedAt) ?? 0)) / 1000) : null,
    costUsd: num(r.costUsd), costKind: text(r.costKind), error: text(r.error) || null,
  }));
}

export function workflowRows(raw: unknown): Row[] {
  if (!isRecord(raw)) return [];
  return list(raw.workflows).map((entry) => {
    const w = isRecord(entry.workflow) ? entry.workflow : {};
    return { id: text(w.id), name: text(w.name), nodes: Array.isArray(w.nodes) ? w.nodes.length : 0, version: num(entry.version) };
  });
}

export interface NodeRow { node: string; state: string; message: string; runId: string | null }
export interface WorkflowRunRow { id: string; workflow: string; state: string; created: number | null; nodes: NodeRow[] }

export function workflowRunRows(raw: unknown): WorkflowRunRow[] {
  if (!isRecord(raw)) return [];
  return list(raw.workflowRuns).map((r) => ({
    id: text(r.id), workflow: text(r.workflowId), state: text(r.state), created: num(r.createdAt),
    nodes: list(r.nodes).map((n) => ({ node: text(n.node), state: text(n.state), message: text(n.message), runId: text(n.runId) || null })),
  }));
}

/** The six states a capability can be in, with the words shown for each. */
export const CAPABILITY_STATES: Readonly<Record<string, { label: string; tone: 'ok' | 'warn' | 'danger' | 'info' | undefined }>> = {
  supported: { label: 'Fully supported', tone: 'ok' },
  partial: { label: 'Partially supported', tone: 'warn' },
  export_only: { label: 'Configuration export only', tone: 'info' },
  runtime_unavailable: { label: 'Runtime unavailable', tone: 'warn' },
  unsupported: { label: 'Unsupported', tone: 'danger' },
  not_verified: { label: 'Not yet verified', tone: undefined },
};

export interface VendorRow { id: string; name: string; configuration: string; runtime: string; adapter: boolean; installed: string | null; capabilities: Record<string, string>; notes: string }

export function vendorRows(raw: unknown): { capabilities: string[]; vendors: VendorRow[] } {
  if (!isRecord(raw) || !isRecord(raw.matrix)) return { capabilities: [], vendors: [] };
  const detected = new Map(list(raw.detected).map((d) => [text(d.vendor), text(d.version) || (d.executable ? 'installed' : '')]));
  const capabilities = Array.isArray(raw.matrix.capabilities) ? raw.matrix.capabilities.filter((c): c is string => typeof c === 'string') : [];
  const vendors = list(raw.matrix.vendors).map((v) => {
    const cells = isRecord(v.capabilities) ? v.capabilities : {};
    return {
      id: text(v.id), name: text(v.name), configuration: text(v.configuration), runtime: text(v.runtime), adapter: v.adapter === true,
      installed: detected.get(text(v.id)) || null, notes: text(v.notes),
      capabilities: Object.fromEntries(capabilities.map((c) => [c, isRecord(cells[c]) ? text((cells[c] as Record<string, unknown>).state) : 'not_verified'])),
    };
  });
  return { capabilities, vendors };
}

/** A capability key such as "headlessExecution" as words. */
export function capabilityLabel(key: string): string {
  const words = key.replace(/([A-Z])/g, ' $1').toLowerCase();
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** The tone of a run or node state. */
export function stateTone(state: string): 'ok' | 'warn' | 'danger' | 'info' | undefined {
  if (state === 'completed' || state === 'enabled' || state === 'active') return 'ok';
  if (['failed', 'timed_out', 'budget_exceeded', 'unknown_outcome', 'interrupted'].includes(state)) return 'danger';
  if (['waiting_for_approval', 'cancelling', 'retrying', 'paused', 'disabled', 'skipped', 'cancelled', 'archived'].includes(state)) return 'warn';
  if (['running', 'preparing', 'queued', 'pending'].includes(state)) return 'info';
  return undefined;
}
