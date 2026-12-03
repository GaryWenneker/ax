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

  const window = isRecord(data.window) && num(data.window.counted) !== null
    ? `Run figures count the latest ${num(data.window.counted)} runs (at most ${num(data.window.limit) ?? '?'}).`
    : null;
  const upcoming = list(data.upcoming)
    .map((entry) => ({ schedule: text(entry.schedule), at: num(entry.at) ?? 0 }))
    .filter((entry) => entry.schedule && entry.at > 0)
    .sort((a, b) => a.at - b.at);
  return { facts, readiness: items, window, killSwitch, upcoming };
}

export interface EventRow {
  id: string;
  type: string;
  source: string;
  at: number | null;
  /** The agent and run whose work produced the event, when one did. */
  origin: string | null;
  depth: number | null;
  /** `processed`, or `waiting` while schedules have not seen it. */
  status: string;
  payload: string;
  [key: string]: string | number | null;
}

export function eventRows(raw: unknown): EventRow[] {
  if (!isRecord(raw)) return [];
  return list(raw.events).map((event) => {
    const agent = text(event.originAgent);
    const run = text(event.causationRun);
    return {
      id: text(event.id), type: text(event.type), source: text(event.source), at: num(event.at),
      origin: agent ? `${agent}${run ? ` (run ${run})` : ''}` : run ? `run ${run}` : null,
      depth: num(event.depth), status: event.processed === true ? 'processed' : 'waiting',
      payload: event.payload === null || event.payload === undefined ? '' : JSON.stringify(event.payload),
    };
  });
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

export interface LimitsForm {
  maxRunsPerDay: string;
  maxCostPerDayUsd: string;
  maxCostPer30DaysUsd: string;
}

/** The stored limits as form text; an absent limit is an empty field. */
export function limitsForm(raw: unknown): LimitsForm {
  const data = isRecord(raw) ? raw : {};
  const field = (key: string) => {
    const value = num(data[key]);
    return value === null ? '' : String(value);
  };
  return { maxRunsPerDay: field('maxRunsPerDay'), maxCostPerDayUsd: field('maxCostPerDayUsd'), maxCostPer30DaysUsd: field('maxCostPer30DaysUsd') };
}

/** What `limitsSet` stores, or what is wrong with the form. An empty field is no limit. */
export function limitsBody(form: LimitsForm): { body: Record<string, number> | null; problems: string[] } {
  const body: Record<string, number> = {};
  const problems: string[] = [];
  const runs = form.maxRunsPerDay.trim();
  if (runs !== '') {
    if (/^\d+$/.test(runs)) body.maxRunsPerDay = Number(runs);
    else problems.push('Runs per day is a whole number of 0 or more.');
  }
  for (const [key, label] of [['maxCostPerDayUsd', 'Cost per day'], ['maxCostPer30DaysUsd', 'Cost per 30 days']] as const) {
    const value = form[key].trim();
    if (value === '') continue;
    const amount = Number(value);
    if (/^\d+(\.\d+)?$/.test(value) && Number.isFinite(amount)) body[key] = amount;
    else problems.push(`${label} is an amount in dollars of 0 or more.`);
  }
  return problems.length > 0 ? { body: null, problems } : { body, problems };
}
