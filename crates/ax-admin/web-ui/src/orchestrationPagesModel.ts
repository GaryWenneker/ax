// What the Overview, Events, Budgets and Audit trail pages know without
// React (SPEC-07 U8, U11, scenario 12). Each overview figure names the server
// field it comes from, and a figure the server did not send says so instead
// of showing 0.

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string => (typeof v === 'string' ? v : '');
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
const list = (v: unknown): Record<string, unknown>[] => (Array.isArray(v) ? v.filter(isRecord) : []);

const NOT_REPORTED = 'not reported';

/** Known cost, unknown cost, or both. An unknown cost is never shown as zero. */
export function knownCost(usd: number | null, unknownRuns: number | null): string {
  if (usd === null && unknownRuns === null) return NOT_REPORTED;
  const unknown = unknownRuns ?? 0;
  const known = usd ?? 0;
  if (unknown > 0 && known === 0) return `unknown (${unknown} run${unknown === 1 ? '' : 's'})`;
  return `$${known.toFixed(2)}${unknown > 0 ? ` + ${unknown} unknown` : ''}`;
}

export interface OverviewFact {
  label: string;
  value: string;
  /** The server field the value comes from. */
  field: string;
  tone?: 'ok' | 'warn' | 'danger' | undefined;
}

export interface ReadinessItem {
  label: string;
  ok: boolean;
  detail: string;
  field: string;
}

export interface OverviewView {
  facts: OverviewFact[];
  readiness: ReadinessItem[];
  /** What the run figures count, or null when the server did not say. */
  window: string | null;
  killSwitch: boolean;
  upcoming: { schedule: string; at: number }[];
}

export function overviewFacts(raw: unknown): OverviewView {
  const data = isRecord(raw) ? raw : {};
  const count = (field: string) => {
    const value = num(data[field]);
    return value === null ? NOT_REPORTED : String(value);
  };
  const ofTotal = (part: string, whole: string) => {
    const a = num(data[part]);
    const b = num(data[whole]);
    return a === null ? NOT_REPORTED : b === null ? String(a) : `${a} of ${b}`;
  };
  const waiting = num(data.waitingForApproval);
  const inWorkflows = num(data.workflowApprovals);
  const rate = num(data.successRate);
  const failures = num(data.recentFailures);
  const blocked = num(data.blocked);
  const facts: OverviewFact[] = [
    { label: 'Running', value: count('running'), field: 'running' },
    { label: 'Queued', value: count('queued'), field: 'queued' },
    {
      label: 'Waiting for approval', field: 'waitingForApproval',
      value: waiting === null ? NOT_REPORTED : inWorkflows !== null && inWorkflows > 0 ? `${waiting} (${inWorkflows} in workflows)` : String(waiting),
      tone: waiting !== null && waiting > 0 ? 'warn' : undefined,
    },
    { label: 'Blocked', value: count('blocked'), field: 'blocked', tone: blocked !== null && blocked > 0 ? 'warn' : undefined },
    { label: 'Recent failures', value: count('recentFailures'), field: 'recentFailures', tone: failures !== null && failures > 0 ? 'danger' : undefined },
    { label: 'Success rate', value: rate === null ? 'no finished run' : `${Math.round(rate * 100)}%`, field: 'successRate' },
    { label: 'Cost', value: knownCost(num(data.knownCostUsd), num(data.runsWithUnknownCost)), field: 'knownCostUsd' },
    { label: 'Agents enabled', value: ofTotal('enabledAgents', 'agents'), field: 'enabledAgents' },
    { label: 'Schedules enabled', value: ofTotal('activeSchedules', 'schedules'), field: 'activeSchedules' },
  ];

  const readiness = isRecord(data.readiness) ? data.readiness : {};
  const module = isRecord(readiness.module) ? readiness.module : null;
  const runtimes = list(readiness.runtimes);
  const killSwitch = data.killSwitch === true;
  const items: ReadinessItem[] = [
    {
      label: 'Module', field: 'readiness.module', ok: module?.enabled === true,
      detail: module === null ? NOT_REPORTED : module.enabled === true ? 'Orchestration is on' : `Off: ${text(module.reason) || 'orchestration is off'}`,
    },
    {
      label: 'Service', field: 'readiness.service', ok: readiness.service === 'running',
      detail: readiness.service === 'running' ? 'The orchestration service runs and executes runs'
        : readiness.service === 'absent' ? 'No orchestration service runs: runs are recorded but not executed' : NOT_REPORTED,
    },
    {
      label: 'Runtimes', field: 'readiness.runtimes', ok: runtimes.length > 0,
      detail: !Array.isArray(readiness.runtimes) ? NOT_REPORTED
        : runtimes.length === 0 ? 'No vendor runtime found on this machine'
          : runtimes.map((runtime) => `${text(runtime.vendor)} ${text(runtime.version)}`.trim()).join(', '),
    },
    {
      label: 'Kill switch', field: 'killSwitch', ok: !killSwitch,
      detail: killSwitch ? 'On: no run starts until it is turned off' : 'Off',
    },
  ];

  // SPEC-11 U5: a server that names the windowed figures counts the others over every run.
  const window = isRecord(data.window) && num(data.window.counted) !== null
    ? Array.isArray(data.window.fields)
      ? `Failures, success rate and cost count the latest ${num(data.window.counted)} runs (at most ${num(data.window.limit) ?? '?'}); running, queued, waiting and blocked count every run.`
      : `Run figures count the latest ${num(data.window.counted)} runs (at most ${num(data.window.limit) ?? '?'}).`
    : null;
  const upcoming = list(data.upcoming)
    .map((entry) => ({ schedule: text(entry.schedule), at: num(entry.at) ?? 0 }))
    .filter((entry) => entry.schedule && entry.at > 0)
    .sort((a, b) => a.at - b.at);
  return { facts, readiness: items, window, killSwitch, upcoming };
}

/** One line of the Health card: a field of the health model (SPEC-11 U5) and its server field. */
export interface HealthRow {
  label: string;
  value: string;
  ok: boolean;
  field: string;
}

const seconds = (ms: number | null): string => (ms === null ? 'unknown' : `${Math.max(0, Math.round(ms / 1000))} s`);

function bytes(value: number): string {
  if (value < 1024) return `${value} B`;
  if (value < 1024 * 1024) return `${(value / 1024).toFixed(1)} KB`;
  return `${(value / (1024 * 1024)).toFixed(1)} MB`;
}

/**
 * The Health card of the Overview: each field of the overview's `health` (the one health model,
 * SPEC-11 U5), from the server's own values. `null` when the server sent no model; a part the model
 * did not read (the module off) has no row.
 */
export function healthRows(raw: unknown): HealthRow[] | null {
  const data = isRecord(raw) ? raw : {};
  if (!isRecord(data.health)) return null;
  const health = data.health;
  const rows: HealthRow[] = [];
  const blockers = Array.isArray(health.blockers) ? health.blockers.map(text).filter(Boolean) : [];
  rows.push({
    label: 'Ready', field: 'health.ready', ok: health.ready === true,
    value: health.ready === true ? 'Runs can execute here' : blockers.length > 0 ? `Not ready: ${blockers.join('; ')}` : 'Not ready',
  });
  const service = isRecord(health.service) ? health.service : {};
  const state = text(service.state);
  rows.push({
    label: 'Service', field: 'health.service', ok: state === 'running',
    value: state === 'running' || state === 'expired'
      ? `${state} in ${text(service.owner) || '?'} (${text(service.host) || '?'}), heartbeat ${seconds(num(service.heartbeatAgeMs))} ago`
      : state === 'none' ? 'No service has held the lease' : state === 'not read' ? 'Not read: the module is off' : NOT_REPORTED,
  });
  const components = isRecord(health.components) ? health.components : {};
  for (const [name, value] of Object.entries(components)) {
    if (!isRecord(value)) continue;
    const failures = num(value.consecutiveFailures) ?? 0;
    const age = num(value.ageMs);
    const error = text(value.lastError);
    rows.push({
      label: `Heartbeat: ${name}`, field: `health.components.${name}`, ok: failures < 3,
      value: `${age === null ? 'never ok' : `last ok ${seconds(age)} ago`}${failures > 0 ? `, ${failures} failures in a row${error ? `: ${error}` : ''}` : ''}`,
    });
  }
  if (isRecord(health.runtimes)) {
    const found = list(health.runtimes.found);
    rows.push({
      label: 'Runtimes', field: 'health.runtimes', ok: found.length > 0,
      value: found.length === 0 ? 'No vendor runtime found on this machine' : found.map((runtime) => `${text(runtime.vendor)} ${text(runtime.version)}`.trim()).join(', '),
    });
  }
  if (isRecord(health.database)) {
    const database = health.database;
    const version = num(database.schemaVersion);
    const expected = num(database.expectedVersion);
    const busy = num(database.busyErrors);
    const wal = num(database.walBytes);
    rows.push({
      label: 'Schema', field: 'health.database.schemaVersion', ok: version !== null && expected !== null && version >= expected,
      value: version === null ? NOT_REPORTED : `step ${version} of ${expected ?? '?'}`,
    });
    rows.push({
      label: 'Busy errors', field: 'health.database.busyErrors', ok: true,
      value: busy === null ? NOT_REPORTED : `${busy} since the server started`,
    });
    rows.push({ label: 'WAL size', field: 'health.database.walBytes', ok: true, value: wal === null ? 'no WAL file' : bytes(wal) });
    rows.push({
      label: 'Integrity', field: 'health.database.incident', ok: database.incident == null,
      value: database.incident == null ? 'none recorded' : 'An incident is recorded: run `ax db repair`',
    });
  }
  if (isRecord(health.runs)) {
    const runs = health.runs;
    const depth = num(runs.queueDepth);
    rows.push({
      label: 'Queue', field: 'health.runs.queueDepth', ok: true,
      value: depth === null ? NOT_REPORTED : `${depth} (${num(runs.queued) ?? 0} queued, ${num(runs.retrying) ?? 0} retrying, ${num(runs.pending) ?? 0} pending)`,
    });
  }
  return rows;
}

export interface EventRow {
  id: string;
  type: string;
  /** As people see it: `external: <source>` for an event from outside ax (SPEC-09 U6). */
  source: string;
  at: number | null;
  correlation: string | null;
  /** The agent and run whose work produced the event, when one did. */
  origin: string | null;
  causeRun: string | null;
  depth: number | null;
  /** What came of it per schedule, in words: "2 schedules: 1 cooldown, 1 started". */
  outcome: string;
  payload: string;
  [key: string]: string | number | null;
}

const short = (id: string) => id.slice(0, 8);

export function eventRows(raw: unknown): EventRow[] {
  if (!isRecord(raw)) return [];
  return list(raw.events).map((event) => {
    const agent = text(event.originAgent);
    const run = text(event.causationRun);
    return {
      id: text(event.id), type: text(event.type), source: text(event.sourceLabel) || text(event.source), at: num(event.at),
      correlation: text(event.correlationId) || null,
      origin: agent ? `${agent}${run ? ` (run ${short(run)})` : ''}` : run ? `run ${short(run)}` : null,
      causeRun: run || null,
      depth: num(event.depth),
      outcome: text(event.outcomeSummary) || (event.processed === true ? 'no schedule acted on it' : 'waiting to be handled'),
      payload: event.payload === null || event.payload === undefined ? '' : JSON.stringify(event.payload),
    };
  });
}

/**
 * The outcomes an event can have for a schedule, for the outcome filter (SPEC-09 U5, C7): every code
 * the server stores in orch_event_outcomes (crates/ax-orchestrator/src/events.rs: refusal, ignore,
 * fire_event, the debounce path, and schedule::fire_outcome).
 */
export const EVENT_OUTCOMES: readonly string[] = ['started', 'skipped', 'refused', 'rate_limited', 'cooldown', 'expired', 'outside_window', 'self_trigger', 'too_deep', 'pending', 'debounced'];

export interface EventFilters { type: string; outcome: string; correlation: string; fromRun: string }

/** The `events` call with the filters that are set; the server filters (SPEC-09 U5). */
export function eventQuery(filters: EventFilters, limit: number): Record<string, unknown> {
  const args: Record<string, unknown> = { action: 'events', limit };
  for (const key of ['type', 'outcome', 'correlation', 'fromRun'] as const) {
    const value = filters[key].trim();
    if (value) args[key] = value;
  }
  return args;
}

export interface EventDetailRow { schedule: string; agent: string | null; workflow: string | null; outcome: string; reason: string; runId: string | null; recorded: boolean; at: number | null }

/** One event as the `event` answer gives it, with a row per listening schedule. */
export function eventDetailOf(raw: unknown): {
  id: string; type: string; source: string; at: number | null; correlation: string | null; causeRun: string | null; originAgent: string | null;
  depth: number | null; processed: boolean; payload: string; rows: EventDetailRow[];
} {
  const e = isRecord(raw) ? raw : {};
  return {
    id: text(e.id), type: text(e.type), source: text(e.sourceLabel) || text(e.source), at: num(e.at), correlation: text(e.correlationId) || null,
    causeRun: text(e.causationRun) || null, originAgent: text(e.originAgent) || null, depth: num(e.depth), processed: e.processed === true,
    payload: e.payload === null || e.payload === undefined ? '' : JSON.stringify(e.payload, null, 2),
    rows: list(e.rows).map((row) => ({
      schedule: text(row.scheduleId), agent: text(row.agent) || null, workflow: text(row.workflow) || null, outcome: text(row.outcome), reason: text(row.reason),
      runId: text(row.runId) || null, recorded: row.recorded === true, at: num(row.at),
    })),
  };
}

/**
 * The detail rows with the workflow each schedule starts (SPEC-10 U2), from a `schedules` answer, for a row
 * the event answer does not name it in (a server from before 10-R11 S3 named a schedule's agent only).
 * Without a schedules read the rows stay as they are.
 */
export function withScheduleTargets(rows: readonly EventDetailRow[], schedules: unknown): EventDetailRow[] {
  if (!isRecord(schedules)) return [...rows];
  const flows = new Map<string, string>();
  for (const record of list(schedules.schedules)) {
    const s = isRecord(record.schedule) ? record.schedule : {};
    if (text(s.workflow)) flows.set(text(s.id), text(s.workflow));
  }
  // A row the server names an agent for is an agent run's (since 10-R12 S1 read from the run itself), also
  // when its schedule starts a workflow now: only a row that names neither is filled in.
  return rows.map((row) => (row.workflow || row.agent || !flows.has(row.schedule) ? row : { ...row, workflow: flows.get(row.schedule) ?? null }));
}

/**
 * What a Listening-schedule row's run id is (review 10-R8 F3): a workflow run when its schedule starts
 * a workflow, an agent run when it names an agent, and unknown when neither is known (the schedule was
 * deleted, or the schedules could not be read): such an id is not linked.
 */
export function listeningRunTarget(row: Pick<EventDetailRow, 'agent' | 'workflow'>): 'workflow' | 'agent' | 'unknown' {
  if (row.workflow) return 'workflow';
  return row.agent ? 'agent' : 'unknown';
}

/**
 * What the Workflows page opens from its address (review 10-R8 F3): `run:<id>` a workflow run in a
 * drawer, read by its id, and `workflow:<id>` that workflow in the designer.
 */
export function workflowsItemOf(item: string | null): { run: string | null; workflow: string | null } {
  const m = item ? /^(run|workflow):(.+)$/.exec(item) : null;
  if (!m) return { run: null, workflow: null };
  const [, kind, value] = m as unknown as [string, string, string];
  return kind === 'run' ? { run: value, workflow: null } : { run: null, workflow: value };
}

/**
 * What the Runs page shows from its address: `run:<id>` opens that run, `event:<id>` and
 * `correlation:<id>` filter the list on the server (SPEC-09 U5).
 */
export function runsFilterOf(item: string | null): { args: Record<string, string>; label: string | null; run: string | null } {
  const m = item ? /^(run|event|correlation):(.+)$/.exec(item) : null;
  if (!m) return { args: {}, label: null, run: null };
  const [, kind, value] = m as unknown as [string, string, string];
  if (kind === 'run') return { args: {}, label: null, run: value };
  if (kind === 'event') return { args: { event: value }, label: `Runs started by event ${value}`, run: null };
  return { args: { correlation: value }, label: `Runs with correlation ${value}`, run: null };
}

/** The Runs page's server filters (SPEC-11 U6): each empty field is no filter. Dates are UTC days. */
export interface RunsFilter { state: string; trigger: string; agent: string; vendor: string; from: string; to: string; query: string }
export const NO_RUNS_FILTER: RunsFilter = { state: '', trigger: '', agent: '', vendor: '', from: '', to: '', query: '' };

const DAY_MS = 86_400_000;

/** A UTC date `YYYY-MM-DD` as the milliseconds of its midnight; null when it is not one. */
export function utcDayMs(date: string): number | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date);
  if (!m) return null;
  const [y, mo, d] = [Number(m[1]), Number(m[2]), Number(m[3])];
  const ms = Date.UTC(y, mo - 1, d);
  const back = new Date(ms);
  return back.getUTCFullYear() === y && back.getUTCMonth() === mo - 1 && back.getUTCDate() === d ? ms : null;
}

/** The `runs` arguments of a filter: From is the start of its day, To the end of its day. */
export function runsQueryArgs(filter: RunsFilter): Record<string, string | number> {
  const args: Record<string, string | number> = {};
  const put = (key: string, value: string) => { if (value.trim()) args[key] = value.trim(); };
  put('state', filter.state);
  put('trigger', filter.trigger);
  put('id', filter.agent);
  put('vendor', filter.vendor);
  const from = utcDayMs(filter.from);
  const to = utcDayMs(filter.to);
  if (from !== null) args.from = from;
  if (to !== null) args.to = to + DAY_MS;
  put('query', filter.query);
  return args;
}

/** What is wrong with a filter, in words, or null. */
export function runsFilterProblem(filter: RunsFilter): string | null {
  for (const [label, value] of [['From', filter.from], ['To', filter.to]] as const) {
    if (value && utcDayMs(value) === null) return `${label} is not a date (YYYY-MM-DD).`;
  }
  const from = utcDayMs(filter.from);
  const to = utcDayMs(filter.to);
  if (from !== null && to !== null && from > to) return 'The From date is after the To date.';
  return null;
}

export interface RunFact { label: string; value: string; field: string }

/** The detail fields of a `run` answer (SPEC-11 U6), each with the server field it comes from. */
export function runDetailFacts(raw: unknown): RunFact[] {
  if (!isRecord(raw) || !isRecord(raw.run)) return [];
  const run = raw.run;
  const version = num(run.agentVersion);
  const usd = num(run.costUsd);
  const kind = text(run.costKind);
  const reference = text(run.triggerRef);
  const attempt = num(run.attempt);
  const snapshot = isRecord(raw.snapshot) ? raw.snapshot : null;
  const manifest = snapshot ? text(snapshot.manifestId) : '';
  return [
    { label: 'Agent revision', value: version === null ? 'unknown' : `v${version}`, field: 'run.agentVersion' },
    { label: 'Runtime', value: text(run.vendor) || 'unknown', field: 'run.vendor' },
    { label: 'Model', value: text(run.model) || "the runtime's default", field: 'run.model' },
    { label: 'Trigger', value: `${text(run.triggerKind) || 'unknown'}${reference ? ` (${reference})` : ''}`, field: 'run.trigger' },
    { label: 'Attempt', value: attempt === null ? 'unknown' : String(attempt), field: 'run.attempt' },
    { label: 'Cost', value: usd === null ? 'unknown' : `$${usd.toFixed(2)}${kind ? ` (${kind})` : ''}`, field: 'run.cost' },
    { label: 'Blocked', value: text(raw.blockingReason) || 'none', field: 'blockingReason' },
    { label: 'Snapshot', value: snapshot ? `${text(snapshot.hash)}${manifest ? ` (manifest ${manifest})` : ''}` : 'none', field: 'snapshot' },
  ];
}

const REPLAYABLE = ['completed', 'failed', 'cancelled', 'timed_out', 'budget_exceeded', 'interrupted', 'unknown_outcome'];

/** Replay is offered for a run that has finished and has a snapshot to replay. */
export function replayable(state: string, snapshot: unknown): boolean {
  return REPLAYABLE.includes(state) && isRecord(snapshot);
}

export interface AuditRow {
  id: string;
  at: number | null;
  actor: string;
  action: string;
  subject: string;
  detail: string | null;
  [key: string]: string | number | null;
}

export function auditRows(raw: unknown): AuditRow[] {
  if (!isRecord(raw)) return [];
  return list(raw.entries).map((entry) => ({
    id: String(num(entry.id) ?? text(entry.id)), at: num(entry.at), actor: text(entry.actor), action: text(entry.action),
    subject: text(entry.subject), detail: text(entry.detail) || null,
  }));
}

/** The scopes a limit binds (SPEC-11 U3), as `limitsSet` takes them. */
export const LIMIT_SCOPES = ['project', 'agent', 'schedule', 'workflow', 'vendor', 'installation'] as const;
/** The calendar periods, in UTC. */
export const LIMIT_PERIODS = ['day', 'week', 'month'] as const;

const PERIOD_WORDS: Record<string, string> = { day: 'per UTC day', week: 'per ISO week (UTC)', month: 'per calendar month (UTC)' };
const TARGET_WORDS: Record<string, string> = { agent: 'An agent limit names the agent.', schedule: 'A schedule limit names the schedule.', workflow: 'A workflow limit names the workflow.', vendor: 'A vendor limit names the vendor.' };

/** True when a limit of `scope` names its target (an agent, schedule, workflow or vendor id). */
export const scopeNeedsTarget = (scope: string): boolean => scope in TARGET_WORDS;

/** One limit as the server lists it: scope, target, period, amounts and where it is stored. */
export interface ScopedLimit {
  scope: string;
  target: string | null;
  period: string;
  maxRuns: number | null;
  maxCostUsd: number | null;
  perRunDefaultUsd: number | null;
  /** `ax.json`, `config.json`, or a setting of before 11-B not migrated yet. */
  source: string;
}

function scopedLimit(entry: Record<string, unknown>): ScopedLimit {
  return {
    scope: text(entry.scope), target: text(entry.target) || null, period: text(entry.period),
    maxRuns: num(entry.maxRuns), maxCostUsd: num(entry.maxCostUsd), perRunDefaultUsd: num(entry.perRunDefaultUsd), source: text(entry.source),
  };
}

/** `agent reviewer, per ISO week (UTC)`. */
export function limitName(limit: Pick<ScopedLimit, 'scope' | 'target' | 'period'>): string {
  const who = limit.target && scopeNeedsTarget(limit.scope) ? `${limit.scope} ${limit.target}` : limit.scope;
  return `${who}, ${PERIOD_WORDS[limit.period] ?? limit.period}`;
}

/** The form of one limit; an absent amount is an empty field. */
export interface LimitForm {
  scope: string;
  target: string;
  period: string;
  maxRuns: string;
  maxCostUsd: string;
  /** What a run reserves under this limit when its agent sets no budget.maxCostUsd (SPEC-11 U1). */
  perRunDefaultUsd: string;
}

/** A stored limit as form text, or an empty project limit per day to add. */
export function limitForm(raw: unknown): LimitForm {
  if (!isRecord(raw)) return { scope: 'project', target: '', period: 'day', maxRuns: '', maxCostUsd: '', perRunDefaultUsd: '' };
  const limit = scopedLimit(raw);
  const field = (value: number | null) => (value === null ? '' : String(value));
  return {
    scope: limit.scope || 'project', target: limit.target ?? '', period: limit.period || 'day',
    maxRuns: field(limit.maxRuns), maxCostUsd: field(limit.maxCostUsd), perRunDefaultUsd: field(limit.perRunDefaultUsd),
  };
}

/** What `limitsSet` stores for the form, or what is wrong with it. An empty amount is left out. */
export function limitBody(form: LimitForm): { body: Record<string, string | number> | null; problems: string[] } {
  const problems: string[] = [];
  const body: Record<string, string | number> = {};
  const scope = form.scope.trim();
  if (!(LIMIT_SCOPES as readonly string[]).includes(scope)) problems.push('The scope is project, agent, schedule, workflow, vendor or installation.');
  body.scope = scope;
  const target = form.target.trim();
  if (scopeNeedsTarget(scope)) {
    if (target === '') problems.push(TARGET_WORDS[scope] as string);
    else body.target = target;
  }
  const period = form.period.trim();
  if (!(LIMIT_PERIODS as readonly string[]).includes(period)) problems.push('The period is a day, a week or a month.');
  body.period = period;
  const runs = form.maxRuns.trim();
  if (runs !== '') {
    if (/^\d+$/.test(runs) && Number(runs) > 0) body.maxRuns = Number(runs);
    else problems.push('Runs is a whole number above 0.');
  }
  for (const [key, label] of [['maxCostUsd', 'Cost'], ['perRunDefaultUsd', 'Per-run default']] as const) {
    const value = form[key].trim();
    if (value === '') continue;
    const amount = Number(value);
    if (/^\d+(\.\d+)?$/.test(value) && Number.isFinite(amount) && amount > 0) body[key] = amount;
    else problems.push(`${label} is an amount in dollars above 0.`);
  }
  if (problems.length === 0 && body.maxRuns === undefined && body.maxCostUsd === undefined && body.perRunDefaultUsd === undefined) {
    problems.push('Set runs, cost or a per-run default.');
  }
  return problems.length > 0 ? { body: null, problems } : { body, problems };
}

/** What `limitsSet` takes to remove `limit`: its scope, target and period. */
export function removeBody(limit: Pick<ScopedLimit, 'scope' | 'target' | 'period'>): Record<string, string | boolean> {
  const body: Record<string, string | boolean> = { scope: limit.scope };
  if (limit.target && scopeNeedsTarget(limit.scope)) body.target = limit.target;
  body.period = limit.period;
  body.remove = true;
  return body;
}

/** One limit as the Budgets page lists it: what it is, what it can promise, how much is used. */
export type BudgetUsageRow = {
  id: string;
  limit: string;
  /** `hard`: checked before the run with a reservation; `estimate`: checked after the run (SPEC-11 U4). */
  kind: string;
  used: string;
  remaining: string;
  /** The figures behind the text, for a bar: null when the server did not send them. */
  usedValue: number | null;
  limitValue: number | null;
  /** `usd` for money, else a count of runs. */
  unit: string;
  /** day, week or month; empty for a limit per run. */
  period: string;
  /** What a limit without an amount does (the per-run cap), in the server's words. */
  note: string;
  /** Money held for runs that have not reported their cost yet. */
  reservedUsd: number | null;
};

export interface BudgetView {
  /** `settings`, `none` or `unreadable`; null from an older server. */
  source: string | null;
  /** The first value that cannot be read, with its text and the error (SPEC-11 U2). */
  unreadable: { raw: string; error: string } | null;
  /** Every value that cannot be read: its file, text and error. */
  errors: { file: string; raw: string; error: string }[];
  /** Every limit that binds runs, narrowest first (SPEC-11 U3). */
  limits: ScopedLimit[];
  usage: BudgetUsageRow[];
  /** The cost per agent, every attempt counted. */
  agents: Record<string, unknown>[];
}

const dollars = (value: number): string => '$' + value.toFixed(2);

/** The `limits` answer as the Budgets page shows it. A figure the server did not send is said, never 0. */
export function budgetView(raw: unknown): BudgetView {
  if (!isRecord(raw)) return { source: null, unreadable: null, errors: [], limits: [], usage: [], agents: [] };
  const source = text(raw.source) || null;
  const unreadable = source === 'unreadable' || text(raw.error) !== ''
    ? { raw: text(raw.raw), error: text(raw.error) }
    : null;
  let errors = list(raw.errors).map((entry) => ({ file: text(entry.file), raw: text(entry.raw), error: text(entry.error) }));
  if (errors.length === 0 && unreadable) errors = [{ file: 'the stored limits', raw: unreadable.raw, error: unreadable.error }];
  const usage = list(raw.usage).map((entry): BudgetUsageRow => {
    const usd = text(entry.unit) === 'usd';
    const amount = (value: number | null): string => (value === null ? NOT_REPORTED : usd ? dollars(value) : String(value));
    const limit = num(entry.limit);
    const used = num(entry.used);
    const remaining = num(entry.remaining);
    const reserved = num(entry.reservedUsd);
    let usedText: string;
    if (limit === null) usedText = text(entry.note) || '—';
    else if (used === null) usedText = NOT_REPORTED;
    else {
      const held = reserved !== null && reserved > 0 ? ' (' + dollars(reserved) + ' reserved, cost not reported yet)' : '';
      usedText = amount(used) + ' of ' + amount(limit) + held;
    }
    const scope = text(entry.scope);
    const id = scope ? `${scope}/${text(entry.target)}/${text(entry.period)}/${text(entry.key)}` : text(entry.key);
    return {
      id, limit: text(entry.label) || text(entry.key), kind: text(entry.kind) || NOT_REPORTED,
      used: usedText, remaining: limit === null ? '—' : amount(remaining),
      usedValue: used, limitValue: limit, unit: text(entry.unit), period: text(entry.period), note: text(entry.note), reservedUsd: reserved,
    };
  });
  return { source, unreadable, errors, limits: list(raw.limits).map(scopedLimit), usage, agents: list(raw.agents) };
}
