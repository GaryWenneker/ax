// What the Agents, Schedules, Workflows, Runs, Workers and Vendors pages know
// without React: how an `ax_orchestration` answer reads, and how rows sort.

import { knownCost } from './orchestrationPagesModel.ts';
import { UI_LOCALE } from './locale.ts';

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
  return typeof ms === 'number' && ms > 0 ? new Date(ms).toLocaleString(UI_LOCALE) : '—';
}

/** A share between 0 and 1 as a percentage, or a dash when there is no run yet. */
export function percent(share: Cell): string {
  return typeof share === 'number' ? `${Math.round(share * 100)}%` : '—';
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
    // SPEC-11 U4: runs of unknown cost are kept and said, never shown as $0.00.
    runsWithUnknownCost: num(a.runsWithUnknownCost),
    cost: text(a.cost) || knownCost(num(a.knownCostUsd), num(a.runsWithUnknownCost)),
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

/**
 * A policy sentence of the server's description as the table shows it: "If a run is still
 * going: skip this one." reads "skip this one". Other sentences stay whole.
 */
export function policyWords(sentence: string): string {
  const m = /^If [^:]+:\s*(.+?)\.?$/.exec(sentence.trim());
  return m ? m[1]! : sentence.trim();
}

/**
 * `notFiring` is the server's sentence for a refused fire, "Not firing: <reason> — <advice>" (SPEC-09
 * U7, review 09-3); null from an older server or for any other outcome.
 */
export interface LastFire { at: number | null; outcome: string; reason: string; runId: string | null; notFiring?: string | null }

/** The `lastFire` of a schedule record, or null before its first fire. */
export function lastFireOf(raw: unknown): LastFire | null {
  if (!isRecord(raw) || !text(raw.outcome)) return null;
  return { at: num(raw.at), outcome: text(raw.outcome), reason: text(raw.reason), runId: text(raw.runId) || null, notFiring: text(raw.notFiring).trim() || null };
}

const OVERLAP_TOKENS: Readonly<Record<string, string>> = { skip: 'skip this one', queue: 'queue this one', replace: 'replace the previous run', parallel: 'run in parallel' };
const MISSED_TOKENS: Readonly<Record<string, string>> = { skip: 'skip the missed times', runOnce: 'run once when back', catchUp: 'catch up (bounded)', reschedule: 'start again from now' };

/**
 * The schedules answer as rows. The words come from the server's `description` (SPEC-09 U4);
 * an answer without one (an older server) falls back to the model's words, never to tokens.
 */
export function scheduleRows(raw: unknown): Row[] {
  if (!isRecord(raw)) return [];
  return list(raw.schedules).map((record) => {
    const s = isRecord(record.schedule) ? record.schedule : {};
    const d = isRecord(record.description) ? record.description : {};
    const fire = lastFireOf(record.lastFire);
    const overlap = text(s.overlap) || 'skip';
    const missed = text(s.missed) || 'skip';
    const kind = isRecord(s.trigger) ? text(s.trigger.kind) : '';
    const enabled = record.enabled === true;
    // Review 09 round 12: the server's planned next fire (`nextFire`, the first time scheduleNext
    // lists); an older server sends only the stored time, which the scheduler fires.
    const planned = 'nextFire' in record;
    const nextFire = isRecord(record.nextFire) && num(record.nextFire.at) !== null ? record.nextFire : null;
    const nextAt = planned ? (nextFire ? num(nextFire.at) : null) : num(record.nextRunAt);
    // Review 09-13: why the server cannot work out the next fire (a stored zone or expression that no
    // longer parses); null when it can, or from an older server.
    const nextFireError = text(record.nextFireError).trim() || null;
    // SPEC-10 U2: a schedule starts an agent or a workflow; `starts` says which in words.
    const workflow = text(s.workflow) || null;
    return {
      id: text(s.id), agent: text(s.agent), workflow, starts: workflow ? `workflow ${workflow}` : `agent ${text(s.agent)}`,
      trigger: text(d.trigger) || describeTrigger(s.trigger, text(s.timezone) || 'UTC'),
      kind,
      endAt: num(s.endAt),
      // Review 09-14: the window and a once's own time, so a finished once says why (`finishedText`).
      startAt: num(s.startAt),
      onceAt: kind === 'once' && isRecord(s.trigger) ? num(s.trigger.at) : null,
      status: enabled ? 'active' : 'paused',
      overlap: text(d.overlap) ? policyWords(text(d.overlap)) : OVERLAP_TOKENS[overlap] ?? overlap,
      missed: text(d.missed) ? policyWords(text(d.missed)) : MISSED_TOKENS[missed] ?? missed,
      description: text(d.text) || null,
      // A paused schedule has no next run, whatever it would fire if resumed.
      nextRun: enabled ? nextAt : null, nextOverdue: enabled && nextFire?.overdue === true ? 1 : 0,
      // No fire time left, by the server's answer, never the browser clock (`finishedStatus`). A next
      // fire that cannot be worked out is not planned, never finished (review 09-13 finding 2).
      finished: enabled && TIME_KINDS.includes(kind) && nextAt === null && !nextFireError ? 1 : 0,
      nextFireError,
      lastRun: num(record.lastRunAt), version: num(record.version),
      lastFireAt: fire?.at ?? null, lastOutcome: fire?.outcome ?? null, lastReason: fire?.reason ?? null, lastRunId: fire?.runId ?? null,
      lastNotFiring: fire?.notFiring ?? null,
    };
  });
}

/**
 * The last fire outcome that is shown as a problem (SPEC-09 U7, G20; review 09-1 finding 3): only a
 * refusal. A cooldown or maxRunsPerHour holds a working schedule back (`heldBack`); missed, skipped
 * and started are not problems. The server stores no other outcome as a schedule's last fire.
 */
export const BLOCKING_OUTCOMES: readonly string[] = ['refused'];

/** What to do about a refused fire, from its reason. */
function advice(reason: string): string {
  if (/\bagent\b.*\bdisabled\b/i.test(reason)) return 'Enable the agent, or pause this schedule.';
  if (/kill switch/i.test(reason)) return 'Turn the kill switch off, or pause this schedule.';
  if (/budget|limit/i.test(reason)) return 'Raise the period limit under Budgets, or wait for the next period.';
  if (/runtime|vendor/i.test(reason)) return 'Install the agent\'s runtime on this machine, or pause this schedule.';
  return 'Fix the cause named here, or pause this schedule.';
}

/** The status of a schedule that would fire but whose last fire was refused: the value the Status column filters on (SPEC-09 U7). */
export const NOT_FIRING = 'Not firing';

/**
 * A refused last fire (SPEC-09 U7; reviews 09-1 finding 2, 09-2 finding 6, 09-3): `status` is only
 * "Not firing", so the Status column groups it; `sentence` is the server's `notFiring` ("Not firing:
 * <reason> — <advice>"), for the cell's second line and the drawer. An older server sends none: the
 * sentence is then built from the reason, and `advice` says what to do (null when the server's
 * sentence holds it). Null when the last fire was not refused. The server clears the last fire when a
 * schedule is saved or resumed.
 */
export function refusedFire(lastFire: LastFire | null | undefined): { status: string; sentence: string; advice: string | null } | null {
  if (!lastFire || !BLOCKING_OUTCOMES.includes(lastFire.outcome)) return null;
  const reason = lastFire.reason || 'no reason was stored';
  if (lastFire.notFiring) return { status: NOT_FIRING, sentence: lastFire.notFiring, advice: null };
  return { status: NOT_FIRING, sentence: `${NOT_FIRING}: ${reason}`, advice: advice(reason) };
}

/** The limit that holds a fire back, by outcome. */
const HELD_BY: Readonly<Record<string, string>> = { cooldown: 'cooldown', rate_limited: 'maxRunsPerHour' };

/**
 * "Last fire held back by <cooldown|maxRunsPerHour>: <reason>", a neutral note for the drawer
 * when a throttle held the last fire back; null otherwise (review 09-1 finding 3).
 */
export function heldBack(lastFire: LastFire | null | undefined): string | null {
  const by = lastFire ? HELD_BY[lastFire.outcome] : undefined;
  if (!lastFire || !by) return null;
  return `Last fire held back by ${by}: ${lastFire.reason || lastFire.outcome.replace(/_/g, ' ')}`;
}

/** The trigger kinds with fire times of their own; only these can run out of them. */
const TIME_KINDS: readonly string[] = ['once', 'cron', 'interval'];

/** The status of an enabled time-based schedule the server plans no fire for: the value the Status column filters on (review 09-12). */
export const FINISHED = 'finished';

/** A once's own time and the start of its window, for `finishedText` (review 09-14). */
export interface OnceWindow { at?: number | null; startAt?: number | null }

/**
 * Why a finished schedule has no fire time left (review 09-13 finding 1), whatever the browser clock
 * says: the server found none. A once whose time lies outside its own start and end (stored before the
 * check that refuses it, review 09-14), else a once time that passed; a cron or interval with an end
 * whose next time would fall after that end (also while the end is still ahead); otherwise plainly none
 * left. The Status cell, the drawer's Next fire times and the agent editor's Next fire say this for a
 * finished row.
 */
export function finishedText(kind: string, endAt: number | null, once: OnceWindow = {}): string {
  if (kind === 'once') {
    const at = once.at ?? null;
    const startAt = once.startAt ?? null;
    const outside = at !== null && ((startAt !== null && at < startAt) || (endAt !== null && at > endAt));
    return outside ? 'No fire time left: its time falls outside its start and end.' : 'No fire time left: the once time has passed.';
  }
  if ((kind === 'cron' || kind === 'interval') && endAt !== null) return 'No fire time left: its next time would fall after its end (endAt).';
  return 'No fire time left.';
}

/**
 * A finished schedule (review 09-12 finding 1): `status` is "finished"; `sentence` says why
 * (`finishedText`, review 09-13 finding 1).
 */
export function finishedStatus(kind: string, endAt: number | null, once: OnceWindow = {}): { status: string; sentence: string } {
  return { status: FINISHED, sentence: finishedText(kind, endAt, once) };
}

/**
 * The sentence of a schedule whose next fire the server cannot work out (`nextFireError`, review
 * 09-13 finding 2): it is shown as "Not firing", with what to do.
 */
export function planningNotFiring(error: string): string {
  return `${NOT_FIRING}: its next fire time cannot be worked out: ${error} — fix the schedule or pause it`;
}

/**
 * `scheduleStatus`, then "Not firing" when it would fire but its last fire was refused or its next fire
 * cannot be worked out (`nextFireError`, review 09-13), then "finished" when the server plans no fire
 * time for it (`finished`, from `scheduleRows`; review 09-12).
 * Order: paused, not running, Not firing, finished, active (or "enabled; host not reported").
 */
export function scheduleStatusWithFire(enabled: boolean, ctx: Parameters<typeof scheduleStatus>[1], lastFire: LastFire | null | undefined, finished: boolean = false, nextFireError: string | null = null): string {
  const status = scheduleStatus(enabled, ctx);
  if (status !== 'active' && status !== 'enabled; host not reported') return status;
  if (nextFireError) return refusedFire(lastFire)?.status ?? NOT_FIRING;
  return refusedFire(lastFire)?.status ?? (finished ? FINISHED : status);
}

/**
 * The short note after an overdue Next run (review 09-12 finding 2): "(overdue)", with the full
 * `OVERDUE_TEXT` as its title and description. Null when the time is not overdue.
 */
export function nextRunNote(row: Row): { text: string; title: string } | null {
  return row.nextOverdue === 1 && row.nextRun !== null && row.nextRun !== undefined ? { text: '(overdue)', title: OVERDUE_TEXT } : null;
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

/** One page of `runs` (SPEC-11 U6): its rows and the cursor of the next page, null on the last. */
export function runsPageOf(raw: unknown): { rows: Row[]; nextCursor: string | null; total: number | null } {
  if (!isRecord(raw)) return { rows: [], nextCursor: null, total: null };
  return { rows: runRows(raw), nextCursor: text(raw.nextCursor) || null, total: num(raw.total) };
}

export function workflowRows(raw: unknown): Row[] {
  if (!isRecord(raw)) return [];
  return list(raw.workflows).map((entry) => {
    const w = isRecord(entry.workflow) ? entry.workflow : {};
    return { id: text(w.id), name: text(w.name), nodes: Array.isArray(w.nodes) ? w.nodes.length : 0, version: num(entry.version) };
  });
}

/** What a schedule row starts (SPEC-10 U2): its workflow when it has one, else its agent. */
export function scheduleTargetOf(row: Row): { kind: 'agent' | 'workflow'; id: string } {
  return typeof row.workflow === 'string' && row.workflow ? { kind: 'workflow', id: row.workflow } : { kind: 'agent', id: String(row.agent ?? '') };
}

/** One stored workflow as the schedule editor's picker lists it: its id, and its name when it has one. */
export interface WorkflowChoice { id: string; label: string }

/** The `workflows` answer as picker choices, ordered by id. */
export function workflowChoices(raw: unknown): WorkflowChoice[] {
  return workflowRows(raw).filter((row) => row.id)
    .map((row) => ({ id: row.id, label: row.name && row.name !== row.id ? `${row.id} (${String(row.name)})` : row.id }))
    .sort((a, b) => a.id.localeCompare(b.id));
}

/**
 * A schedule that starts a workflow, as the designer lists it (SPEC-10 U2: trigger badges). `status`
 * is the truthful status the Schedules page shows (review 10-R8 F2): paused, not running (module, kill
 * switch, host), Not firing, finished, active, or "enabled; host not reported"; `sentence` says why
 * for Not firing and finished, empty otherwise. Not firing can have two reasons, a refused last fire and a
 * next fire that cannot be worked out; both are said, refused first, as the Schedules page does (review 10-R9 A1).
 */
export interface WorkflowTrigger { id: string; kind: string; description: string; status: string; sentences: string[] }

/** What a schedule's status depends on beside the schedule itself (SPEC-07 U8). */
export interface ScheduleContext { module: boolean; killSwitch: boolean | null; host: 'running' | 'absent' | null }

/**
 * The context of the truthful schedule status from an `overview` answer: the kill switch and whether
 * the host runs. Without an overview (not read yet, or refused) both are not reported, so no schedule
 * reads "active". The module is on, or the orchestration pages would not show.
 */
export function scheduleContextOf(overview: unknown): ScheduleContext {
  const data = isRecord(overview) ? overview : {};
  const service = isRecord(data.readiness) ? data.readiness.service : undefined;
  return {
    module: true,
    killSwitch: typeof data.killSwitch === 'boolean' ? data.killSwitch : null,
    host: service === 'running' || service === 'absent' ? service : null,
  };
}

const NO_CONTEXT: ScheduleContext = { module: true, killSwitch: null, host: null };

/**
 * The truthful status of a schedule row (from `scheduleRows`) and why (review 10-R8 F2): the status
 * the Schedules page filters on, with the server's Not firing sentence and the sentence of a next fire
 * that cannot be worked out (both when both hold, review 10-R9 A1), or why a finished schedule has no
 * fire time left; empty for any other.
 */
export function truthfulScheduleStatus(row: Row, ctx: ScheduleContext = NO_CONTEXT): { status: string; sentences: string[] } {
  const fire = row.lastOutcome
    ? { at: num(row.lastFireAt), outcome: String(row.lastOutcome), reason: String(row.lastReason ?? ''), runId: row.lastRunId ? String(row.lastRunId) : null, notFiring: row.lastNotFiring ? String(row.lastNotFiring) : null }
    : null;
  const nextFireError = typeof row.nextFireError === 'string' && row.nextFireError ? row.nextFireError : null;
  const status = scheduleStatusWithFire(row.status === 'active', ctx, fire, row.finished === 1, nextFireError);
  if (status === NOT_FIRING) {
    const refused = refusedFire(fire)?.sentence;
    return { status, sentences: [refused, nextFireError ? planningNotFiring(nextFireError) : null].filter((s): s is string => !!s) };
  }
  if (status === FINISHED) {
    return { status, sentences: [finishedText(String(row.kind ?? ''), num(row.endAt), { at: num(row.onceAt), startAt: num(row.startAt) })] };
  }
  return { status, sentences: [] };
}

/** The mark and tone of a truthful schedule status (review 10-R8 F2): words with a mark, and only active is green. */
export function scheduleStatusBadge(status: string): { icon: string; tone: 'ok' | 'warn' | 'danger' | undefined } {
  if (status === NOT_FIRING) return { icon: 'warning', tone: 'danger' };
  if (status === FINISHED) return { icon: 'check', tone: undefined };
  if (status === 'active') return { icon: 'pass', tone: 'ok' };
  if (status === 'paused') return { icon: 'debug-pause', tone: 'warn' };
  if (status.startsWith('not running')) return { icon: 'circle-slash', tone: 'warn' };
  return { icon: 'question', tone: undefined };
}

/** The schedules in a `schedules` answer that start `workflowId`, ordered by id, each with its truthful status. */
export function workflowTriggers(raw: unknown, workflowId: string, ctx: ScheduleContext = NO_CONTEXT): WorkflowTrigger[] {
  if (!workflowId) return [];
  return scheduleRows(raw).filter((row) => row.workflow === workflowId).map((row) => ({
    id: String(row.id), kind: String(row.kind ?? '') || 'unknown', description: String(row.trigger ?? ''),
    ...truthfulScheduleStatus(row, ctx),
  })).sort((a, b) => a.id.localeCompare(b.id));
}

export interface NodeRow { node: string; state: string; message: string; runId: string | null }
export interface WorkflowRunRow { id: string; workflow: string; state: string; created: number | null; nodes: NodeRow[]; scheduleId: string | null; triggerKind: string }

export function workflowRunRows(raw: unknown): WorkflowRunRow[] {
  if (!isRecord(raw)) return [];
  return list(raw.workflowRuns).map((r) => ({
    id: text(r.id), workflow: text(r.workflowId), state: text(r.state), created: num(r.createdAt),
    scheduleId: text(r.scheduleId) || null, triggerKind: text(r.triggerKind),
    nodes: list(r.nodes).map((n) => ({ node: text(n.node), state: text(n.state), message: text(n.message), runId: text(n.runId) || null })),
  }));
}

/** How many runs a schedule's History lists, and the read it makes (review 09-8 F1, 10-R8 F1). */
export const SCHEDULE_HISTORY_LIMIT = 20;
export function scheduleHistoryArgs(id: string): { action: 'scheduleHistory'; id: string; limit: number } {
  return { action: 'scheduleHistory', id, limit: SCHEDULE_HISTORY_LIMIT };
}

/**
 * The workflow runs a schedule started, newest first, from its `scheduleHistory` answer (SPEC-10 U2,
 * review 10-R8 F1): the server reads them by the schedule's id, so the runs of another schedule of the
 * same workflow do not push them out. Null for an answer without `workflowRuns` (an older server),
 * which does not say the schedule started none.
 */
export function scheduleWorkflowRuns(raw: unknown): WorkflowRunRow[] | null {
  if (!isRecord(raw) || !Array.isArray(raw.workflowRuns)) return null;
  return workflowRunRows(raw).sort((a, b) => (b.created ?? 0) - (a.created ?? 0));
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

/** A minute step (`*` then `/step`): every `step` minutes only when the step divides the hour; otherwise the minutes it fires at (review 09-16). */
function everyMinutes(step: string): string {
  const n = Number(step);
  if (n === 0) return `Every ${step} minutes`;
  if (n > 59) return 'Every hour, on the hour';
  if (60 % n === 0) return `Every ${n} minutes`;
  const minutes: number[] = [];
  for (let m = 0; m < 60; m += n) minutes.push(m);
  return `Every hour at minutes ${minutes.slice(0, -1).join(', ')} and ${minutes[minutes.length - 1]}`;
}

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
  if (step && hour === '*' && everyDay && weekday === '*') return everyMinutes(step[1] ?? '');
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

export interface FilterRow { key: string; value: string }

/**
 * A schedule as the form holds it. Number fields are text, as typed: an empty
 * one is not sent, so the server's default applies (SPEC-09 U1, U2).
 */
export interface ScheduleForm {
  /** What a fire starts (SPEC-10 U2): an agent, or a workflow stored as `workflow: id`. */
  target: 'agent' | 'workflow'; workflow: string;
  id: string; agent: string; kind: 'cron' | 'interval' | 'once' | 'startup' | 'manual' | 'event';
  expression: string; everyMinutes: number; at: string; eventType: string;
  timezone: string; overlap: string; missed: string; prompt: string;
  /** Event trigger fields. */
  filter: FilterRow[]; debounceSecs: string; maxWaitSecs: string; cooldownSecs: string; maxDepth: string; allowSelf: boolean; maxAgeSecs: string;
  /** Fields of every kind. `startAt` and `endAt` are wall times in `timezone`. */
  maxRunsPerHour: string; maxConcurrent: string; catchUpLimit: string; startAt: string; endAt: string; priority: string;
}

export const EMPTY_SCHEDULE: ScheduleForm = {
  target: 'agent', workflow: '',
  id: '', agent: '', kind: 'cron', expression: '*/30 * * * *', everyMinutes: 30, at: '', eventType: 'git.commit',
  // SPEC-09 C2: a new schedule runs once after the times it missed.
  timezone: 'UTC', overlap: 'skip', missed: 'runOnce', prompt: '',
  filter: [], debounceSecs: '', maxWaitSecs: '', cooldownSecs: '', maxDepth: '', allowSelf: false, maxAgeSecs: '',
  maxRunsPerHour: '', maxConcurrent: '', catchUpLimit: '', startAt: '', endAt: '', priority: '',
};

/** The event types ax records itself (the server's `KNOWN_EVENT_TYPES`); others are `custom.<name>`. */
export const KNOWN_EVENT_TYPES: readonly string[] = [
  'run.completed', 'run.failed', 'spec.updated', 'spec.approved', 'plan.updated', 'plan.approved', 'memory.changed', 'git.commit',
];

/** The event type choice that stands for `custom.<name>`. */
export const CUSTOM_EVENT = 'custom';
const CUSTOM_PREFIX = 'custom.';

/** A custom type as the server takes it: `custom.` and a-z, 0-9, dot, dash, underscore; 100 characters at most. */
export function isCustomEventType(name: string): boolean {
  return name.length <= 100 && /^custom\.[a-z0-9._-]+$/.test(name);
}

/** A stored type that is neither one ax records nor `custom.<…>` (stored before the rule): the server no longer accepts it. */
const isLegacyEventType = (eventType: string): boolean => eventType !== '' && !KNOWN_EVENT_TYPES.includes(eventType) && !eventType.startsWith(CUSTOM_PREFIX);

/**
 * The choice and the custom name the form shows for an event type. A legacy type is its own
 * choice (`legacy`), so the form shows what it holds instead of `custom.<it>` (review 09-1 finding 6).
 */
export function eventTypeChoice(eventType: string): { choice: string; customName: string; legacy?: true } {
  if (KNOWN_EVENT_TYPES.includes(eventType)) return { choice: eventType, customName: '' };
  if (isLegacyEventType(eventType)) return { choice: eventType, customName: '', legacy: true };
  return { choice: CUSTOM_EVENT, customName: eventType.slice(CUSTOM_PREFIX.length) };
}

/** What the editor says about a stored legacy type; null otherwise. */
export function legacyEventTypeNote(eventType: string): string | null {
  return isLegacyEventType(eventType)
    ? `The stored type ${eventType} is no longer accepted: change it to one of the types ax records or to custom.<name>.`
    : null;
}

/** The event type from the choice and, for a custom one, its name. */
export function eventTypeFromChoice(choice: string, customName: string): string {
  return choice === CUSTOM_EVENT ? `${CUSTOM_PREFIX}${customName}` : choice;
}

export interface EventTypeInfo { type: string; description: string; reserved: boolean }

/** The `eventTypes` answer: each known type with what records it, and the custom rule. */
export function eventTypesOf(raw: unknown): { types: EventTypeInfo[]; custom: string } {
  if (!isRecord(raw)) return { types: [], custom: '' };
  return {
    types: list(raw.types).map((t) => ({ type: text(t.type), description: text(t.description), reserved: t.reserved === true })),
    custom: text(raw.custom),
  };
}

const whole = (value: string): number | null => (/^-?\d+$/.test(value.trim()) ? Number(value.trim()) : null);
const set = (value: string): boolean => value.trim() !== '';

/**
 * The policy fields the form shows (review 09-1 finding 6): `maxConcurrent` only with overlap
 * `parallel`, `catchUpLimit` only with missed `catchUp`. The server uses them only then. A hidden
 * one is not checked, and a value typed in it is not sent; an edit keeps the stored value as it was
 * (AOO-07-05, `editedSchedule`). The form keeps its text, so choosing the policy again shows it.
 */
const POLICY_FIELDS: readonly { key: 'maxConcurrent' | 'catchUpLimit'; shown: (form: ScheduleForm) => boolean }[] = [
  { key: 'maxConcurrent', shown: (form) => form.overlap === 'parallel' },
  { key: 'catchUpLimit', shown: (form) => form.missed === 'catchUp' },
];
const policyFieldShown = (form: ScheduleForm, key: keyof ScheduleForm): boolean => POLICY_FIELDS.find((field) => field.key === key)?.shown(form) ?? true;

/** The definition the server stores, from the form. Empty optional fields are left out. */
export function scheduleBody(form: ScheduleForm): Record<string, unknown> {
  let trigger: Record<string, unknown>;
  if (form.kind === 'cron') trigger = { kind: 'cron', expression: form.expression.trim() };
  else if (form.kind === 'interval') trigger = { kind: 'interval', everySecs: Math.round(form.everyMinutes * 60) };
  else if (form.kind === 'once') trigger = { kind: 'once', at: zonedToUtc(form.at, form.timezone) ?? 0 };
  else if (form.kind === 'event') {
    trigger = { kind: 'event', eventType: form.eventType.trim() };
    if (form.filter.length > 0) trigger.filter = Object.fromEntries(form.filter.map((row) => [row.key.trim(), row.value]));
    for (const key of ['debounceSecs', 'maxWaitSecs', 'cooldownSecs', 'maxDepth'] as const) if (set(form[key])) trigger[key] = whole(form[key]) ?? form[key];
    if (form.allowSelf) trigger.allowSelf = true;
    if (set(form.maxAgeSecs)) trigger.maxAgeSecs = whole(form.maxAgeSecs) ?? form.maxAgeSecs;
  } else trigger = { kind: form.kind };
  const body: Record<string, unknown> = { id: form.id.trim(), ...(form.target === 'workflow' ? { workflow: form.workflow } : { agent: form.agent }), trigger, timezone: form.timezone, overlap: form.overlap, missed: form.missed, prompt: form.prompt };
  for (const key of ['maxRunsPerHour', 'maxConcurrent', 'catchUpLimit', 'priority'] as const) if (set(form[key]) && policyFieldShown(form, key)) body[key] = whole(form[key]) ?? form[key];
  for (const key of ['startAt', 'endAt'] as const) if (set(form[key])) body[key] = zonedToUtc(form[key], form.timezone) ?? form[key];
  return body;
}

/** The form's fields that are numbers, with their label, server name and bounds (SPEC-09 U2). */
const NUMBER_FIELDS: readonly { key: keyof ScheduleForm; label: string; min: number; max: number; event: boolean }[] = [
  { key: 'debounceSecs', label: 'Debounce', min: 0, max: 86_400, event: true },
  { key: 'cooldownSecs', label: 'Cooldown', min: 0, max: 86_400, event: true },
  { key: 'maxDepth', label: 'Max depth', min: 1, max: 10, event: true },
  { key: 'maxAgeSecs', label: 'Max age', min: 1, max: 604_800, event: true },
  { key: 'maxRunsPerHour', label: 'Runs per hour', min: 1, max: 3600, event: false },
  { key: 'maxConcurrent', label: 'At the same time', min: 1, max: 100, event: false },
  { key: 'catchUpLimit', label: 'Catch-up limit', min: 0, max: 50, event: false },
];

const inBounds = (value: string, min: number, max: number): boolean => {
  const n = /^\d+$/.test(value.trim()) ? Number(value.trim()) : null;
  return n !== null && n >= min && n <= max;
};

/** What the form cannot send yet, in words that name the field; empty when it can be previewed. */
export function scheduleProblems(form: ScheduleForm, edit: { stored: unknown } | null = null): string[] {
  const problems: string[] = [];
  if (!/^[a-z0-9][a-z0-9-]{0,63}$/.test(form.id.trim())) problems.push('The id is 1 to 64 of a-z, 0-9 and -.');
  if (form.target === 'workflow') {
    if (!form.workflow) problems.push('Choose a workflow.');
  } else if (!form.agent) problems.push('Choose an agent.');
  if (form.kind === 'cron' && form.expression.trim().split(/\s+/).length !== 5) problems.push('A cron expression has five fields.');
  if (form.kind === 'interval' && !(form.everyMinutes * 60 >= 10)) problems.push('An interval is at least 10 seconds.');
  if (form.kind === 'once' && !form.at) problems.push('Choose a date and time.');
  else if (form.kind === 'once' && zonedToUtc(form.at, form.timezone) === null) problems.push(`The time cannot be read in ${form.timezone}.`);
  const event = form.kind === 'event';
  if (event) {
    const type = form.eventType.trim();
    if (!type) problems.push('Name the event type.');
    else if (!KNOWN_EVENT_TYPES.includes(type) && !isCustomEventType(type)) {
      problems.push('Event type (eventType) is one of the types ax records, or custom.<name> with a-z, 0-9, dot, dash and underscore.');
    }
    if (form.filter.length > 16) problems.push('Filter (filter) has at most 16 rows.');
    const seen = new Set<string>();
    for (const row of form.filter) {
      const key = row.key.trim();
      if (!key) problems.push('A filter row needs a key.');
      else if (!/^[A-Za-z0-9_.-]{1,64}$/.test(key)) problems.push(`Filter key "${key}" is 1 to 64 of A-Z, a-z, 0-9, underscore, dot and dash.`);
      else if (seen.has(key)) problems.push(`Filter key "${key}" is used twice.`);
      if (key) seen.add(key);
      if ([...row.value].length > 256) problems.push(`Filter value of "${key}" is at most 256 characters.`);
    }
  }
  for (const field of NUMBER_FIELDS) {
    if ((field.event && !event) || !policyFieldShown(form, field.key)) continue;
    const value = String(form[field.key]);
    if (set(value) && !inBounds(value, field.min, field.max)) problems.push(`${field.label} (${field.key}) is a whole number from ${field.min} to ${field.max}.`);
  }
  if (event && set(form.maxWaitSecs)) {
    const least = inBounds(form.debounceSecs, 0, 86_400) ? Number(form.debounceSecs.trim()) : 0;
    if (!inBounds(form.maxWaitSecs, least, 864_000)) problems.push(`Max wait (maxWaitSecs) is a whole number from ${least} to 864000.`);
  }
  if (set(form.priority) && whole(form.priority) === null) problems.push('Priority (priority) is a whole number.');
  const start = set(form.startAt) ? zonedToUtc(form.startAt, form.timezone) : null;
  const end = set(form.endAt) ? zonedToUtc(form.endAt, form.timezone) : null;
  if (set(form.startAt) && start === null) problems.push(`Start (startAt) cannot be read in ${form.timezone}.`);
  if (set(form.endAt) && end === null) problems.push(`End (endAt) cannot be read in ${form.timezone}.`);
  // Review 09-15: the window is judged on the milliseconds Save sends (`scheduleSendBody`), as the
  // server judges it: an unchanged fold-hour or seconds-precise stored time keeps its stored value.
  const sent = scheduleSendBody(form, edit);
  const sentStart = num(sent.startAt);
  const sentEnd = num(sent.endAt);
  if (sentStart !== null && sentEnd !== null && sentEnd <= sentStart) problems.push('End (endAt) is after the start (startAt).');
  // SPEC-09 C8, review 09-14: a once fires only inside its own window; the server refuses it the same way.
  const trigger = isRecord(sent.trigger) ? sent.trigger : null;
  const onceAt = form.kind === 'once' && form.at && trigger?.kind === 'once' ? num(trigger.at) : null;
  if (onceAt !== null && ((sentStart !== null && onceAt < sentStart) || (sentEnd !== null && onceAt > sentEnd))) {
    problems.push('The once time must lie between Starts at (startAt) and Ends at (endAt).');
  }
  return problems;
}

/** One time of the editor's calendar: yours, on the schedule's clock ('' when this browser cannot read it), and a clock change mark. */
export interface CalendarTime { at: number; yours: string; wall: string; dst: string | null }

/** True when this browser can show a clock in `zone`. */
export function zoneReadable(zone: string): boolean {
  return partsIn(0, zone) !== null;
}

/** The hint above the editor's calendar: what its days and its two clocks are (review 09-4). */
export function CALENDAR_HINT(zone: string): string {
  return zoneReadable(zone)
    ? `Days on the clock of ${zone}; each time is yours, with your date when it is another day for you, then the schedule's.`
    : `This browser cannot show the clock of ${zone}: days and times are yours.`;
}

/** An offset in milliseconds as the server writes it: "+02:00". */
function offsetText(offset: number): string {
  const minutes = Math.round(Math.abs(offset) / MINUTE);
  return `${offset < 0 ? '-' : '+'}${pad(Math.floor(minutes / 60))}:${pad(minutes % 60)}`;
}

/**
 * True when `at` sits at a clock change in `zone` (SPEC-09 C9): its wall time happens twice (the
 * autumn fold), or the minute before it was on an earlier offset (right after the spring gap).
 */
function atClockChange(at: number, zone: string): boolean {
  const here = offsetAt(at, zone);
  if (here === null) return false;
  const wall = at + here;
  for (const probe of [at - 14 * HOUR, at + 14 * HOUR]) {
    const other = offsetAt(probe, zone);
    if (other !== null && other !== here && offsetAt(wall - other, zone) === other) return true;
  }
  const before = offsetAt(at - MINUTE, zone);
  return before !== null && before < here;
}

/** HH:MM on the clock of `zone`, with its offset at a clock change; '' for a zone this browser cannot read. */
function clockAt(at: number, zone: string): string {
  const p = partsIn(at, zone);
  if (!p) return '';
  const offset = atClockChange(at, zone) ? offsetAt(at, zone) : null;
  return `${pad(p.h)}:${pad(p.mi)}${offset === null ? '' : ` ${offsetText(offset)}`}`;
}

/**
 * Fire times grouped per day of the schedule's `zone`, in order: the editor's calendar (review 09-3
 * G8/U3). Each time is said in the viewer's zone (`yours`, with the viewer's date when that is
 * another day than the heading, review 09-4) and on the schedule's clock (`wall`). A time at a clock
 * change carries its offset, and one on another offset than the time before it carries the mark the
 * Upcoming week shows (SPEC-09 C9, G10). For a zone this browser cannot read the days and times are
 * the viewer's only: `wall` is '' rather than another zone's clock.
 */
export function calendar(times: readonly number[], zone: string = viewerZone(), viewer: string = viewerZone()): { key: string; day: string; times: CalendarTime[] }[] {
  const readable = zoneReadable(zone);
  const days = new Map<string, { key: string; day: string; times: CalendarTime[] }>();
  let previous: number | null = null;
  for (const at of [...times].sort((a, b) => a - b)) {
    const { key, label } = dayOf(at, readable ? zone : viewer);
    const found = days.get(key) ?? { key, day: label, times: [] };
    const mine = dayOf(at, viewer);
    const yours = mine.key === key ? clockAt(at, viewer) : `${mine.label} ${clockAt(at, viewer)}`;
    const offset = readable ? offsetAt(at, zone) : null;
    const dst = offset !== null && previous !== null && offset !== previous ? `Clock change: ${zone} is now at ${offsetText(offset)}` : null;
    if (offset !== null) previous = offset;
    found.times.push({ at, yours, wall: readable ? clockAt(at, zone) : '', dst });
    days.set(key, found);
  }
  return [...days.values()];
}

/**
 * The editor preview's times with the schedule's clock, as `scheduleNext` entries say it:
 * "YYYY-MM-DD HH:MM +HH:MM <zone>" (review 09-3 G8). '' for a zone this browser does not know.
 */
export function previewTimesOf(times: readonly number[], zone: string): { at: number; local: string }[] {
  return times.map((at) => {
    const wall = wallTimeIn(at, zone);
    const offset = wall ? offsetAt(at, zone) : null;
    if (!wall || offset === null) return { at, local: '' };
    return { at, local: `${wall.replace('T', ' ')} ${offsetText(offset)} ${zone}` };
  });
}

/**
 * The zones the timezone select offers: UTC, the zones to keep that the browser does not list (the
 * form's value and the opened schedule's stored zone, aliases such as Asia/Kolkata or US/Eastern,
 * review 09-3 and 09-4), then the browser's zones.
 */
export function zoneOptions(zones: readonly string[], current: string, stored: string = ''): string[] {
  const rest = zones.filter((zone) => zone !== 'UTC');
  const extra = [...new Set([current, stored])].filter((zone) => zone && zone !== 'UTC' && !rest.includes(zone));
  return ['UTC', ...extra, ...rest];
}

/** The tabs of one agent, in the order the page shows them. */

/** A value as short readable text for a detail row. */
export function show(value: unknown): string {
  if (value === null || value === undefined || value === '') return '—';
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

/** Every run state, in the server's order: the Runs page's State filter (SPEC-11 U6). */
export const RUN_STATES: readonly string[] = ['pending', 'queued', 'preparing', 'waiting_for_approval', 'running', 'cancelling', 'completed', 'failed', 'cancelled', 'timed_out', 'budget_exceeded', 'retrying', 'skipped', 'interrupted', 'unknown_outcome'];
/** A person can cancel a run in these states. */
export const CANCELLABLE_RUN_STATES: readonly string[] = ['pending', 'queued', 'preparing', 'waiting_for_approval', 'running'];
/** Nothing more happens to a run in these states without a person. */
export const FINISHED_RUN_STATES: readonly string[] = ['completed', 'failed', 'cancelled', 'timed_out', 'budget_exceeded', 'skipped', 'interrupted', 'unknown_outcome'];

/** The most log lines one `run` call returns (SPEC-11 U6: `logs(after_seq, limit)`). */
export const RUN_LOG_PAGE = 500;

/**
 * The next `run` call of a run detail: only the lines after `lastSeq`, a page at a time, and none once the
 * run has finished and the server said no more lines follow (`more`).
 */
export function nextRunCall(id: string, state: string, lastSeq: number, more = false): { action: 'run'; id: string; afterSeq: number; limit: number } | null {
  return FINISHED_RUN_STATES.includes(state) && !more ? null : { action: 'run', id, afterSeq: lastSeq, limit: RUN_LOG_PAGE };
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

/** A stored schedule as the form shows it; times on the schedule's own clock. */
export function scheduleForm(stored: unknown): ScheduleForm {
  const s = isRecord(stored) ? stored : {};
  const trigger = isRecord(s.trigger) ? s.trigger : {};
  const kind = text(trigger.kind);
  const timezone = text(s.timezone) || 'UTC';
  const known = ['cron', 'interval', 'once', 'startup', 'manual', 'event'] as const;
  const field = (record: Record<string, unknown>, key: string): string => (num(record[key]) !== null ? String(num(record[key])) : '');
  const wall = (value: unknown): string => (num(value) !== null ? wallTimeIn(num(value)!, timezone) : '');
  const event = kind === 'event';
  const filter = event && isRecord(trigger.filter) ? Object.entries(trigger.filter).map(([key, value]) => ({ key, value: typeof value === 'string' ? value : String(value) })) : [];
  return {
    ...EMPTY_SCHEDULE,
    id: text(s.id), agent: text(s.agent), timezone,
    target: text(s.workflow) ? 'workflow' : 'agent', workflow: text(s.workflow),
    kind: (known as readonly string[]).includes(kind) ? (kind as ScheduleForm['kind']) : 'cron',
    expression: kind === 'cron' ? text(trigger.expression) : EMPTY_SCHEDULE.expression,
    everyMinutes: kind === 'interval' ? (num(trigger.everySecs) ?? 0) / 60 : EMPTY_SCHEDULE.everyMinutes,
    at: kind === 'once' ? wall(trigger.at) : '',
    eventType: event ? text(trigger.eventType) : EMPTY_SCHEDULE.eventType,
    overlap: text(s.overlap) || 'skip', missed: text(s.missed) || EMPTY_SCHEDULE.missed, prompt: text(s.prompt),
    filter,
    debounceSecs: event ? field(trigger, 'debounceSecs') : '', maxWaitSecs: event ? field(trigger, 'maxWaitSecs') : '',
    cooldownSecs: event ? field(trigger, 'cooldownSecs') : '', maxDepth: event ? field(trigger, 'maxDepth') : '',
    allowSelf: event && trigger.allowSelf === true, maxAgeSecs: event ? field(trigger, 'maxAgeSecs') : '',
    maxRunsPerHour: field(s, 'maxRunsPerHour'), maxConcurrent: field(s, 'maxConcurrent'), catchUpLimit: field(s, 'catchUpLimit'),
    startAt: wall(s.startAt), endAt: wall(s.endAt), priority: field(s, 'priority'),
  };
}

/**
 * The stored schedule with the form's fields changed; the fields the form does not show stay.
 * The form shows every trigger field, so the trigger is the form's. A time the form shows in
 * minutes keeps its stored milliseconds while it is unchanged; a cleared field is removed.
 */
export function editedSchedule(stored: unknown, form: ScheduleForm): Record<string, unknown> {
  const before = isRecord(stored) ? stored : {};
  const body = scheduleBody(form);
  const result: Record<string, unknown> = { ...before, ...body };
  for (const key of ['maxRunsPerHour', 'maxConcurrent', 'catchUpLimit', 'priority', 'startAt', 'endAt']) if (!(key in body)) delete result[key];
  // A schedule starts an agent or a workflow, never both (SPEC-10 U2): the one not chosen goes.
  delete result[form.target === 'workflow' ? 'agent' : 'workflow'];
  // A policy field the form hides goes back as stored (AOO-07-05): the user cannot see it, so did not change it.
  for (const { key, shown } of POLICY_FIELDS) {
    if (shown(form)) continue;
    if (key in before) result[key] = before[key];
    else delete result[key];
  }
  const sameTime = (value: unknown, wall: string) => num(value) !== null && wall !== '' && wallTimeIn(num(value)!, form.timezone) === wall;
  for (const key of ['startAt', 'endAt'] as const) if (sameTime(before[key], form[key])) result[key] = before[key];
  // A stored zone this browser cannot read shows a stored time as empty (scheduleForm): left empty,
  // the user did not clear it, so it goes back as stored, also when another zone is picked. The
  // stored time is an instant, so it holds in any zone (review 09-5, 09-6, AOO-07-05).
  if (!zoneReadable(typeof before.timezone === 'string' ? before.timezone : form.timezone)) {
    for (const key of ['startAt', 'endAt'] as const) if (form[key] === '' && num(before[key]) !== null) result[key] = before[key];
  }
  const storedTrigger = isRecord(before.trigger) ? before.trigger : null;
  const trigger = body.trigger as Record<string, unknown>;
  if (trigger.kind === 'once' && storedTrigger?.kind === 'once' && sameTime(storedTrigger.at, form.at)) result.trigger = { ...trigger, at: storedTrigger.at };
  return result;
}

/**
 * The body Save sends, and so the body Check and preview sends (review 09-8 F3): an edit of a stored
 * schedule is that schedule with the form's changes (`editedSchedule`), so a fold-hour time and a window
 * in a zone the browser cannot read are previewed as they are stored; a new schedule is the form's body.
 */
export function scheduleSendBody(form: ScheduleForm, edit: { stored: unknown } | null): Record<string, unknown> {
  return edit ? editedSchedule(edit.stored, form) : scheduleBody(form);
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


// SPEC-09 U3: upcoming fire times of every schedule, in the viewer's zone beside the schedule's own.

export interface UpcomingEntry {
  scheduleId: string; agent: string; workflow?: string | null; at: number; atUtc: string; local: string; timezone: string; offset: string; dstShift: boolean;
  trigger: string; overlap: string; missed: string;
}

/** An enabled schedule whose fire times the server cannot work out (`unplanned`, review 09-14). */
export interface Unplanned { scheduleId: string; error: string }

/** The warning line for one unplanned schedule, the words `ax schedule upcoming` prints too. */
export function unplannedText(unplanned: Unplanned): string {
  return `${unplanned.scheduleId}: its next fire time cannot be worked out: ${unplanned.error}`;
}

/**
 * Fix batch 11, part C: an open question (a confirm dialog) whose row a later read no longer offers (the
 * run ended, the row was deleted elsewhere) closes; this says so and that nothing was done from here.
 */
export function unaskedText(of: string, title: string): string {
  return `Nothing was done: ${of} changed while "${title}" was open, so the question was closed.`;
}

/** The `scheduleUpcoming` answer. `unplanned` is empty from an older server that sends none. */
export function upcomingOf(raw: unknown): { entries: UpcomingEntry[]; capped: boolean; cap: number; unplanned: Unplanned[] } {
  if (!isRecord(raw)) return { entries: [], capped: false, cap: 0, unplanned: [] };
  const entries = list(raw.entries).filter((e) => num(e.at) !== null).map((e) => ({
    scheduleId: text(e.scheduleId), agent: text(e.agent), workflow: text(e.workflow) || null, at: num(e.at)!, atUtc: text(e.atUtc), local: text(e.local), timezone: text(e.timezone),
    offset: text(e.offset), dstShift: e.dstShift === true, trigger: text(e.trigger), overlap: text(e.overlap), missed: text(e.missed),
  }));
  const unplanned = list(raw.unplanned).filter((u) => text(u.scheduleId)).map((u) => ({ scheduleId: text(u.scheduleId), error: text(u.error) }));
  return { entries, capped: raw.capped === true, cap: num(raw.cap) ?? 0, unplanned };
}

export interface UpcomingTime {
  key: string; scheduleId: string; agent: string; at: number;
  /** HH:MM in the viewer's zone. */
  viewerTime: string;
  /** The schedule's own clock, with offset and zone, as the server gives it. */
  authoritative: string;
  utc: string;
  /** The clock change mark in words, or null. */
  dst: string | null;
  policies: string;
  trigger: string;
}

export interface UpcomingDay { key: string; label: string; times: UpcomingTime[] }

const WEEKDAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
const pad = (n: number) => String(n).padStart(2, '0');

/** The browser's own zone. */
export function viewerZone(): string {
  return Intl.DateTimeFormat(UI_LOCALE).resolvedOptions().timeZone || 'UTC';
}

function dayOf(ms: number, zone: string): { key: string; label: string } {
  const p = partsIn(ms, zone) ?? partsIn(ms, 'UTC')!;
  const weekday = new Date(Date.UTC(p.y, p.mo - 1, p.d)).getUTCDay();
  return { key: `${p.y}-${pad(p.mo)}-${pad(p.d)}`, label: `${WEEKDAYS[weekday]} ${p.d} ${MONTHS[p.mo - 1]}` };
}

function timeOf(entry: UpcomingEntry, zone: string): UpcomingTime {
  const p = partsIn(entry.at, zone) ?? partsIn(entry.at, 'UTC')!;
  return {
    key: `${entry.scheduleId}-${entry.at}`, scheduleId: entry.scheduleId, agent: entry.agent, at: entry.at,
    viewerTime: `${pad(p.h)}:${pad(p.mi)}`, authoritative: entry.local, utc: entry.atUtc,
    dst: entry.dstShift ? `Clock change: ${entry.timezone} is now at ${entry.offset}` : null,
    policies: [entry.overlap, entry.missed].filter(Boolean).join(' '), trigger: entry.trigger,
  };
}

/** Upcoming times per day of the viewer's zone, in order; only days with a time. */
export function upcomingDays(entries: readonly UpcomingEntry[], zone: string = viewerZone()): UpcomingDay[] {
  const days = new Map<string, UpcomingDay>();
  for (const entry of [...entries].sort((a, b) => a.at - b.at || a.scheduleId.localeCompare(b.scheduleId))) {
    const day = dayOf(entry.at, zone);
    const found = days.get(day.key) ?? { ...day, times: [] };
    found.times.push(timeOf(entry, zone));
    days.set(day.key, found);
  }
  return [...days.values()];
}

/** Seven days of the viewer's zone from the day of `fromMs`, each with its times, empty days too. */
export function weekDays(fromMs: number, entries: readonly UpcomingEntry[], zone: string = viewerZone()): UpcomingDay[] {
  const byDay = new Map(upcomingDays(entries, zone).map((day) => [day.key, day]));
  const week: UpcomingDay[] = [];
  const seen = new Set<string>();
  // Noon steps of a day, so a clock change never skips or repeats a day.
  const first = partsIn(fromMs, zone) ?? partsIn(fromMs, 'UTC')!;
  for (let i = 0; week.length < 7 && i < 10; i++) {
    const day = dayOf(Date.UTC(first.y, first.mo - 1, first.d + i, 12), 'UTC');
    if (seen.has(day.key)) continue;
    seen.add(day.key);
    week.push(byDay.get(day.key) ?? { ...day, times: [] });
  }
  return week;
}

/**
 * The end of the seventh day of `zone` from `now`: the local midnight that starts the eighth day. It is
 * exclusive: a fire at that midnight belongs to the eighth day, which the week calendar does not show
 * (review 09-2 finding 1).
 */
export function upcomingWeekEnd(now: number, zone: string = viewerZone()): number {
  const today = partsIn(now, zone) ?? partsIn(now, 'UTC')!;
  // Date.UTC rolls the day over the month; the local midnight is read on the zone's clock.
  const eighth = new Date(Date.UTC(today.y, today.mo - 1, today.d + 7));
  const wall = `${eighth.getUTCFullYear()}-${pad(eighth.getUTCMonth() + 1)}-${pad(eighth.getUTCDate())}T00:00`;
  return zonedToUtc(wall, zone) ?? zonedToUtc(wall, 'UTC')!;
}

/**
 * Whether an upcoming answer went stale: one of its times has passed since it was read (review 09-5).
 * A time after the end of the seventh day is still ahead, so an answer holding only such times is a
 * true "nothing this week", not an old one.
 */
export function upcomingPassed(entries: readonly UpcomingEntry[], now: number): boolean {
  return entries.some((entry) => entry.at < now);
}

/**
 * The upcoming times the list, the week calendar and the Overview's next runs show at `now`: from now
 * to the end of the seventh day of `zone`, that end excluded, so the list and the week hold the same
 * times (review 09-2 findings 1 and 2). The read asks the server's default window, now to seven days
 * later; it holds these days except, in a week whose clock goes back an hour, a fire in the last hour
 * of the seventh day read in the first hour of today.
 */
export function upcomingInWeek(entries: readonly UpcomingEntry[], now: number, zone: string = viewerZone()): UpcomingEntry[] {
  const end = upcomingWeekEnd(now, zone);
  return entries.filter((entry) => entry.at >= now && entry.at < end);
}

/**
 * Whether the server's cap hid times of this week (review 09-8 F4): the server caps over its own window,
 * now to seven days later, which reaches past the end of the seventh local day. Only when the latest time
 * it returned is before that end did the cap cut inside the week; otherwise every time of the week is shown.
 */
export function upcomingCappedInWeek(read: { entries: readonly Pick<UpcomingEntry, 'at'>[]; capped: boolean; cap?: number }, now: number, zone: string = viewerZone()): boolean {
  if (!read.capped || read.entries.length === 0) return false;
  const last = Math.max(...read.entries.map((entry) => entry.at));
  return last < upcomingWeekEnd(now, zone);
}

/**
 * What a schedule without a next fire time says (review 09-1 finding 5, review 09-2 finding 5): a once
 * time that passed; a cron or interval past its end (endAt) when that end has passed, and otherwise
 * plainly no fire time in the coming period (a cron that never matches, a start far ahead); an event,
 * startup or manual trigger has no fire time of its own. `endAt` is milliseconds since the epoch. The
 * editor preview reads a draft with it; a stored row the server calls finished says `finishedText`.
 */
export function noFireTimeText(kind: string, endAt: number | null = null, now: number = Date.now()): string {
  if (kind === 'once') return 'No fire time left: the once time has passed.';
  if (kind === 'cron' || kind === 'interval') {
    return endAt !== null && endAt <= now ? 'No fire time left: it is after its end (endAt).' : 'No fire time in the coming period.';
  }
  return 'No fire time of its own: it runs on an event, at startup or when triggered.';
}

/** A Check and preview answer, with the form it was asked for as `key`. */
export interface HeldSchedulePreview { key: string; times: number[]; error: string | null }

/** The key of the form a preview is asked for. */
export function previewKeyOf(form: ScheduleForm): string {
  return JSON.stringify(scheduleBody(form));
}

/**
 * The preview that belongs to `form`: an answer asked for another version of it is not one (review
 * 09-1 finding 8), so a late answer to a check sent before an edit does not enable Save.
 */
export function currentPreview(preview: HeldSchedulePreview | null, form: ScheduleForm): HeldSchedulePreview | null {
  return preview && preview.key === previewKeyOf(form) ? preview : null;
}

/** The first `count` upcoming times in order, each with its day in the viewer's zone (the Overview's next runs). */
export function nextUpcoming(entries: readonly UpcomingEntry[], count: number, zone: string = viewerZone()): (UpcomingTime & { day: string })[] {
  return upcomingDays(entries, zone).flatMap((day) => day.times.map((t) => ({ ...t, day: day.label }))).slice(0, count);
}

/**
 * What an overdue next fire time says: it passed without a fire (no scheduler ran, or the kill switch held it), and the
 * scheduler's next pass fires it once it runs (reviews 09-9, 09-10).
 */
export const OVERDUE_TEXT = 'overdue: passed without a fire; the scheduler fires it on its next pass once it runs';

/**
 * A `scheduleNext` answer: each time with the schedule's own clock, or bare times from an older server (G8).
 * `overdue` marks a time that passed without a fire; the server lists those first (review 09-9).
 */
export function nextTimesOf(raw: unknown): { at: number; local: string; overdue: boolean }[] {
  if (!isRecord(raw)) return [];
  if (Array.isArray(raw.entries)) return list(raw.entries).filter((e) => num(e.at) !== null).map((e) => ({ at: num(e.at)!, local: text(e.local), overdue: e.overdue === true }));
  return Array.isArray(raw.times) ? raw.times.filter((t): t is number => num(t) !== null).map((at) => ({ at, local: '', overdue: false })) : [];
}

/**
 * A restored (persisted) answer is old until the read returns (`at` is 0), and an answer in memory is
 * old while a read is in flight (`refreshing`), whatever its age (review 09-4). When it has nothing
 * left to show, its times having passed, it is loading, not "nothing fires" (review 09-3). A failed
 * read stays the failure: `error` is kept and shown first.
 */
export function restoredAsLoading<Q extends { result: { structuredContent: unknown; isError: boolean } | null; error: string | null; loading: boolean; refreshing?: boolean; at: number }>(
  query: Q,
  isEmpty: (data: unknown) => boolean,
  hadData: (data: unknown) => boolean = () => true,
): Q {
  if (query.error || !query.result || query.result.isError) return query;
  const data = query.result.structuredContent ?? null;
  if (!isEmpty(data)) return query;
  // A restored answer may be old, so it is loading. An answer read in this page is loading only
  // while a read runs and only when it held times that have all passed since: an answer the
  // server sent empty is still true, and shows no skeleton at each refresh (review 09-4).
  const stale = query.at === 0 || (Boolean(query.refreshing) && hadData(data));
  if (!stale) return query;
  return { ...query, result: null, loading: true, refreshing: false };
}
