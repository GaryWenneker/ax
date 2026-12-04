// What the Agents, Schedules, Workflows, Runs, Workers and Vendors pages know
// without React: how an `ax_orchestration` answer reads, and how rows sort.

export type Cell = string | number | null;
export type Row = { id: string } & Record<string, Cell>;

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

export interface VendorRow { id: string; name: string; configuration: string; runtime: string; adapter: boolean; installed: string | null; capabilities: Record<string, string>; sources: Record<string, string | null>; notes: string }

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
      sources: Object.fromEntries(capabilities.map((c) => [c, isRecord(cells[c]) ? text((cells[c] as Record<string, unknown>).source) || null : null])),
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

// Editors: what the forms know without React.

/** Parses the structured source of a definition. JSON only: the server stores JSON. */
export function parseSource(source: string): { value: Record<string, unknown> | null; error: string | null } {
  if (!source.trim()) return { value: null, error: 'The definition is empty.' };
  try {
    const value: unknown = JSON.parse(source);
    return isRecord(value) ? { value, error: null } : { value: null, error: 'A definition is a JSON object.' };
  } catch (e) {
    return { value: null, error: e instanceof Error ? e.message : 'This is not valid JSON.' };
  }
}

export const CRON_PRESETS: readonly { label: string; expression: string }[] = [
  { label: 'Every 30 minutes', expression: '*/30 * * * *' },
  { label: 'Every hour', expression: '0 * * * *' },
  { label: 'Every day at 02:30', expression: '30 2 * * *' },
  { label: 'Weekdays at 09:00', expression: '0 9 * * 1-5' },
  { label: 'Mondays at 08:00', expression: '0 8 * * 1' },
  { label: 'First day of the month at 06:00', expression: '0 6 1 * *' },
];

const DAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday'];
const two = (n: string) => n.padStart(2, '0');

/**
 * A cron expression in words, for the common shapes. Anything else is shown
 * as its five fields, so the description never says more than the expression.
 */
export function describeCron(expression: string): string {
  const parts = expression.trim().split(/\s+/);
  if (parts.length !== 5) return 'A cron expression has five fields: minute, hour, day of month, month, day of week.';
  const [minute, hour, day, month, weekday] = parts as [string, string, string, string, string];
  const plain = (field: string) => /^\d+$/.test(field);
  const everyDay = day === '*' && month === '*';
  const step = /^\*\/(\d+)$/.exec(minute);
  if (step && hour === '*' && everyDay && weekday === '*') return `Every ${step[1]} minutes`;
  if (plain(minute) && hour === '*' && everyDay && weekday === '*') return minute === '0' ? 'Every hour, on the hour' : `Every hour at minute ${minute}`;
  if (plain(minute) && plain(hour)) {
    const at = `${two(hour)}:${two(minute)}`;
    if (everyDay && weekday === '*') return `Every day at ${at}`;
    if (everyDay && weekday === '1-5') return `Weekdays at ${at}`;
    if (everyDay && plain(weekday)) return `Every ${DAYS[Number(weekday)] ?? `day ${weekday}`} at ${at}`;
    if (plain(day) && month === '*' && weekday === '*') return `Day ${day} of every month at ${at}`;
  }
  return `minute ${minute}, hour ${hour}, day of month ${day}, month ${month}, day of week ${weekday}`;
}

export interface ScheduleForm {
  id: string; agent: string; kind: 'cron' | 'interval' | 'once' | 'startup' | 'manual' | 'event';
  expression: string; everyMinutes: number; at: string; eventType: string;
  timezone: string; overlap: string; missed: string; prompt: string;
}

export const EMPTY_SCHEDULE: ScheduleForm = {
  id: '', agent: '', kind: 'cron', expression: '*/30 * * * *', everyMinutes: 30, at: '', eventType: 'git.commit',
  timezone: 'UTC', overlap: 'skip', missed: 'skip', prompt: '',
};

/** The definition the server stores, from the form. */
export function scheduleBody(form: ScheduleForm): Record<string, unknown> {
  const trigger: Record<string, unknown> =
    form.kind === 'cron' ? { kind: 'cron', expression: form.expression.trim() }
      : form.kind === 'interval' ? { kind: 'interval', everySecs: Math.round(form.everyMinutes * 60) }
        : form.kind === 'once' ? { kind: 'once', at: zonedToUtc(form.at, form.timezone) ?? 0 }
          : form.kind === 'event' ? { kind: 'event', eventType: form.eventType.trim() }
            : { kind: form.kind };
  return { id: form.id.trim(), agent: form.agent, trigger, timezone: form.timezone, overlap: form.overlap, missed: form.missed, prompt: form.prompt };
}

/** What the form cannot send yet, in words; empty when it can be previewed. */
export function scheduleProblems(form: ScheduleForm): string[] {
  const problems: string[] = [];
  if (!/^[a-z0-9][a-z0-9-]{0,63}$/.test(form.id.trim())) problems.push('The id is 1 to 64 of a-z, 0-9 and -.');
  if (!form.agent) problems.push('Choose an agent.');
  if (form.kind === 'cron' && form.expression.trim().split(/\s+/).length !== 5) problems.push('A cron expression has five fields.');
  if (form.kind === 'interval' && !(form.everyMinutes * 60 >= 10)) problems.push('An interval is at least 10 seconds.');
  if (form.kind === 'once' && !form.at) problems.push('Choose a date and time.');
  else if (form.kind === 'once' && zonedToUtc(form.at, form.timezone) === null) problems.push(`The time cannot be read in ${form.timezone}.`);
  if (form.kind === 'event' && !form.eventType.trim()) problems.push('Name the event type.');
  return problems;
}

/** Fire times grouped per local calendar day, in order: the calendar view. */
export function calendar(times: readonly number[]): { day: string; times: string[] }[] {
  const days = new Map<string, string[]>();
  for (const time of times) {
    const date = new Date(time);
    const day = date.toLocaleDateString(undefined, { weekday: 'short', year: 'numeric', month: 'short', day: 'numeric' });
    const list = days.get(day) ?? [];
    list.push(date.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' }));
    days.set(day, list);
  }
  return [...days].map(([day, list]) => ({ day, times: list }));
}

export interface GraphNode { id: string; kind: string; label: string; needs: string[]; column: number; row: number }

/**
 * Lays a workflow out in columns: a node sits one column after the last node
 * it needs. `error` names what stops the layout: a missing node or a cycle.
 */
export function workflowGraph(definition: Record<string, unknown> | null): { nodes: GraphNode[]; columns: number; rows: number; error: string | null } {
  const empty = { nodes: [], columns: 0, rows: 0 };
  if (!definition) return { ...empty, error: null };
  const raw = list(definition.nodes);
  if (raw.length === 0) return { ...empty, error: 'A workflow needs at least one node.' };
  const ids = raw.map((n) => text(n.id));
  if (new Set(ids).size !== ids.length || ids.some((id) => !id)) return { ...empty, error: 'Every node needs its own id.' };
  const needs = new Map(raw.map((n) => [text(n.id), Array.isArray(n.needs) ? n.needs.filter((x): x is string => typeof x === 'string') : []]));
  for (const [id, wanted] of needs) {
    const missing = wanted.find((need) => !needs.has(need));
    if (missing) return { ...empty, error: `Node ${id} needs ${missing}, which does not exist.` };
  }
  const column = new Map<string, number>();
  let left = ids.filter((id) => !column.has(id));
  while (left.length > 0) {
    const ready = left.filter((id) => (needs.get(id) ?? []).every((need) => column.has(need)));
    if (ready.length === 0) return { ...empty, error: `These nodes wait for each other: ${left.join(', ')}.` };
    for (const id of ready) column.set(id, Math.max(-1, ...(needs.get(id) ?? []).map((need) => column.get(need) ?? 0)) + 1);
    left = left.filter((id) => !column.has(id));
  }
  const perColumn = new Map<number, number>();
  const nodes = raw.map((n) => {
    const id = text(n.id);
    const at = column.get(id) ?? 0;
    const row = perColumn.get(at) ?? 0;
    perColumn.set(at, row + 1);
    const kind = text(n.kind);
    return { id, kind, label: kind === 'agent' ? text(n.agent) : kind === 'wait' ? `wait ${num(n.secs) ?? 0}s` : kind, needs: needs.get(id) ?? [], column: at, row };
  });
  return { nodes, columns: Math.max(...nodes.map((n) => n.column)) + 1, rows: Math.max(...perColumn.values()), error: null };
}

/** The tabs of one agent, in the order the page shows them. */

/** A value as short readable text for a detail row. */
export function show(value: unknown): string {
  if (value === null || value === undefined || value === '') return '-';
  if (Array.isArray(value)) return value.length === 0 ? 'none' : value.map((item) => (typeof item === 'string' ? item : JSON.stringify(item))).join(', ');
  if (typeof value === 'object') return JSON.stringify(value);
  return String(value);
}

// SPEC-07 U9: a wall time in a schedule's own timezone, with Intl only.

/** The parts of `ms` as a clock in `zone` shows them, or null for an unknown zone. */
function partsIn(ms: number, zone: string): { y: number; mo: number; d: number; h: number; mi: number } | null {
  let format: Intl.DateTimeFormat;
  try {
    format = new Intl.DateTimeFormat('en-US', { timeZone: zone, hourCycle: 'h23', year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' });
  } catch {
    return null;
  }
  const part = Object.fromEntries(format.formatToParts(new Date(ms)).map((p) => [p.type, p.value]));
  return { y: Number(part.year), mo: Number(part.month), d: Number(part.day), h: Number(part.hour) % 24, mi: Number(part.minute) };
}

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;

/** The UTC offset of `zone` at `ms`, in milliseconds; null for an unknown zone. */
function offsetAt(ms: number, zone: string): number | null {
  const at = ms - (((ms % MINUTE) + MINUTE) % MINUTE);
  const p = partsIn(at, zone);
  return p ? Date.UTC(p.y, p.mo - 1, p.d, p.h, p.mi) - at : null;
}

/** The earliest instant whose clock in `zone` shows `wall` (a wall time as UTC ms); undefined when none does. */
function firstInstant(wall: number, zone: string): number | undefined {
  // The offsets around the wall time cover both sides of a clock change.
  const offsets = new Set<number>();
  for (const probe of [wall - 14 * HOUR, wall, wall + 14 * HOUR]) {
    const offset = offsetAt(probe, zone);
    if (offset !== null) offsets.add(offset);
  }
  const instants = [...offsets].map((offset) => wall - offset).filter((at) => offsetAt(at, zone) === wall - at);
  return instants.length ? Math.min(...instants) : undefined;
}

/**
 * `YYYY-MM-DDTHH:MM` read as a clock in `zone`, as UTC milliseconds; null when either cannot be read.
 *
 * Clock changes (SPEC-09 C9), as the server fires a schedule: a wall time that does not exist (the
 * spring gap) is the first valid minute after it, and a wall time that happens twice (the autumn
 * fold) is its first occurrence.
 */
export function zonedToUtc(wall: string, zone: string): number | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})$/.exec(wall.trim());
  if (!m) return null;
  const want = Date.UTC(Number(m[1]), Number(m[2]) - 1, Number(m[3]), Number(m[4]), Number(m[5]));
  if (offsetAt(want, zone) === null) return null;
  // Inside a gap no instant shows the wall time: step a minute at a time, as the server does (at most 3 hours).
  for (let step = 0; step <= 180; step++) {
    const found = firstInstant(want + step * MINUTE, zone);
    if (found !== undefined) return found;
  }
  return null;
}

/** UTC milliseconds as `YYYY-MM-DDTHH:MM` on a clock in `zone` (the form's value); '' for an unknown zone. */
export function wallTimeIn(ms: number, zone: string): string {
  const p = partsIn(ms, zone);
  if (!p) return '';
  const two = (n: number) => String(n).padStart(2, '0');
  return `${p.y}-${two(p.mo)}-${two(p.d)}T${two(p.h)}:${two(p.mi)}`;
}

// SPEC-07 U10 and U12: the run states the server names (orchestrationContract.json keeps them in step).

/** A person can cancel a run in these states. */
export const CANCELLABLE_RUN_STATES: readonly string[] = ['pending', 'queued', 'preparing', 'waiting_for_approval', 'running'];
/** Nothing more happens to a run in these states without a person. */
export const FINISHED_RUN_STATES: readonly string[] = ['completed', 'failed', 'cancelled', 'timed_out', 'budget_exceeded', 'skipped', 'interrupted', 'unknown_outcome'];

/** The next `run` call of a run detail: only the lines after `lastSeq`, and none once the run has finished. */
export function nextRunCall(id: string, state: string, lastSeq: number): { action: 'run'; id: string; afterSeq: number } | null {
  return FINISHED_RUN_STATES.includes(state) ? null : { action: 'run', id, afterSeq: lastSeq };
}

export interface LogLine { seq: number; text: string }

/** New lines added after the ones held, each sequence number once. */
export function mergeLogs(held: readonly LogLine[], incoming: readonly LogLine[]): { lines: LogLine[]; lastSeq: number } {
  const seen = new Set(held.map((line) => line.seq));
  const lines = [...held];
  for (const line of incoming) {
    if (!seen.has(line.seq)) {
      seen.add(line.seq);
      lines.push(line);
    }
  }
  lines.sort((a, b) => a.seq - b.seq);
  return { lines, lastSeq: lines.length > 0 ? lines[lines.length - 1]!.seq : 0 };
}

// SPEC-07 U8: statuses that say what is true.

/** A schedule is active only when it is enabled, the module is on, the kill switch is off and a host runs. */
export function scheduleStatus(enabled: boolean, ctx: { module: boolean; killSwitch: boolean | null; host: 'running' | 'absent' | null }): string {
  if (!enabled) return 'paused';
  if (!ctx.module) return 'not running: module off';
  if (ctx.killSwitch === true) return 'not running: kill switch';
  if (ctx.host === 'absent') return 'not running: no host';
  if (ctx.killSwitch === null || ctx.host === null) return 'enabled; host not reported';
  return 'active';
}

/** Whether the orchestration service (the host) runs, as the `workers` answer says. */
export function workerHost(raw: unknown): 'running' | 'absent' | 'not reported' {
  const host = isRecord(raw) ? raw.host : undefined;
  return host === 'running' || host === 'absent' ? host : 'not reported';
}

/** A capability's source as a link (a documentation URL) or as text (a recorded run). */
export function sourceLink(source: string | null | undefined): { href: string | null; label: string } | null {
  if (!source) return null;
  if (source.startsWith('https://')) return { href: source, label: source.slice('https://'.length) };
  if (source.startsWith('run:')) return { href: null, label: `recorded run ${source.slice('run:'.length)}` };
  return { href: null, label: source };
}

// AOO-07-05: editors that never replace a definition without saying so.

/** A stored schedule as the form shows it; a once time on the schedule's own clock. */
export function scheduleForm(stored: unknown): ScheduleForm {
  const s = isRecord(stored) ? stored : {};
  const trigger = isRecord(s.trigger) ? s.trigger : {};
  const kind = text(trigger.kind);
  const timezone = text(s.timezone) || 'UTC';
  const known = ['cron', 'interval', 'once', 'startup', 'manual', 'event'] as const;
  return {
    ...EMPTY_SCHEDULE,
    id: text(s.id), agent: text(s.agent), timezone,
    kind: (known as readonly string[]).includes(kind) ? (kind as ScheduleForm['kind']) : 'cron',
    expression: kind === 'cron' ? text(trigger.expression) : EMPTY_SCHEDULE.expression,
    everyMinutes: kind === 'interval' ? (num(trigger.everySecs) ?? 0) / 60 : EMPTY_SCHEDULE.everyMinutes,
    at: kind === 'once' && num(trigger.at) !== null ? wallTimeIn(num(trigger.at)!, timezone) : '',
    eventType: kind === 'event' ? text(trigger.eventType) : EMPTY_SCHEDULE.eventType,
    overlap: text(s.overlap) || 'skip', missed: text(s.missed) || 'skip', prompt: text(s.prompt),
  };
}

/** The stored schedule with the form's fields changed; the fields the form does not show stay. */
export function editedSchedule(stored: unknown, form: ScheduleForm): Record<string, unknown> {
  const before = isRecord(stored) ? stored : {};
  const body = scheduleBody(form);
  // The same kind of trigger keeps what the form does not show (an event's filter,
  // debounce, cooldown, depth, allowSelf); another kind starts from the form alone.
  const storedTrigger = isRecord(before.trigger) ? before.trigger : null;
  const trigger = body.trigger as Record<string, unknown>;
  const merged = storedTrigger && storedTrigger.kind === trigger.kind ? { ...storedTrigger, ...trigger } : trigger;
  return { ...before, ...body, trigger: merged };
}

/** A save: `create` for a new id, `basedOn` the version a change starts from. */
export function saveArgs(action: string, body: Record<string, unknown>, basedOn: number | null): Record<string, unknown> {
  return basedOn === null ? { action, body, create: true } : { action, body, basedOn };
}

/** A refused save: an id that is taken, a newer stored version, or another reason. */
export function saveRefusal(message: string): { kind: 'exists' | 'conflict' | 'other'; message: string; advice: string } {
  if (/\bexists:/.test(message)) return { kind: 'exists', message, advice: 'Choose another id.' };
  if (/\bconflict:/.test(message)) return { kind: 'conflict', message, advice: 'Someone saved a newer version. Reload it, compare, and make the change again.' };
  return { kind: 'other', message, advice: '' };
}

/**
 * Why the lists are degraded (SPEC-07 U2): no orchestration service holds the
 * lease here, so runs are recorded but not executed. Null when it runs or the
 * overview did not say.
 */
export function hostDegraded(overview: unknown): string | null {
  // With the module off nothing new is recorded; the off panel says that instead.
  if (isRecord(overview) && isRecord(overview.module) && overview.module.enabled === false) return null;
  const readiness = isRecord(overview) && isRecord(overview.readiness) ? overview.readiness : null;
  return readiness?.service === 'absent'
    ? 'The orchestration service does not run here: runs are recorded but not executed until it runs.'
    : null;
}

/**
 * Review 6: the last good read of an editor. A refusal or a missing answer keeps
 * what was read before, so a failed refresh does not empty the stored version,
 * the comparison or the module state.
 */
export function keptRead(previous: unknown, current: { isError: boolean; structuredContent: unknown } | null | undefined): unknown {
  return current && !current.isError ? current.structuredContent : previous;
}

/** One agent's read: its stored definition and version, and whether the module is off. */
export function agentRead(data: unknown): { version: number | null; definition: unknown; moduleOff: boolean } {
  const read = isRecord(data) ? data : {};
  const agent = isRecord(read.agent) ? read.agent : {};
  return {
    version: typeof agent.version === 'number' ? agent.version : null,
    definition: agent.definition,
    moduleOff: readSaysOff(read),
  };
}

/** True when a read of stored data says the module is off (it carries `module.enabled: false`). */
export function readSaysOff(data: unknown): boolean {
  return isRecord(data) && isRecord(data.module) && data.module.enabled === false;
}
