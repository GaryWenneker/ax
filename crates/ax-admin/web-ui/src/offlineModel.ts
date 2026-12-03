// The offline event spool (`ax_offline`) as the Offline & recovery page shows
// it. Every field is checked on its own. A number the server did not send is
// `null` and is shown as UNKNOWN: it is never turned into a zero.

type Fields = Record<string, unknown>;
const fields = (v: unknown): Fields => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Fields) : {});
const count = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) && v >= 0 ? v : null);
const text = (v: unknown): string | null => (typeof v === 'string' && v !== '' ? v : null);
const bool = (v: unknown): boolean | null => (typeof v === 'boolean' ? v : null);
const list = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const strings = (v: unknown): string[] => list(v).filter((s): s is string => typeof s === 'string');

/** What a missing value reads as. */
export const UNKNOWN = 'UNKNOWN';

export function shown(n: number | null): string {
  return n === null ? UNKNOWN : n.toLocaleString('en-US');
}

/** "45 s", "12 min", "3 h", "2 days"; UNKNOWN without a value. */
export function age(seconds: number | null): string {
  if (seconds === null) return UNKNOWN;
  if (seconds < 60) return `${Math.round(seconds)} s`;
  const m = Math.round(seconds / 60);
  if (m < 60) return `${m} min`;
  const h = Math.round(m / 60);
  if (h < 48) return `${h} h`;
  return `${Math.round(h / 24)} days`;
}

// ---------- Status ----------

export interface Counts {
  pending: number | null;
  pendingIncomplete: number | null;
  processing: number | null;
  synced: number | null;
  rejected: number | null;
  conflicts: number | null;
  ignored: number | null;
}

export interface SyncMetrics {
  runs: number | null;
  failures: number | null;
  consecutiveFailures: number | null;
  lastAttemptAt: string | null;
  lastSuccessAt: string | null;
  lastFailureAt: string | null;
  lastDurationMs: number | null;
  lastTrigger: string | null;
  lastOutcome: string | null;
  lastError: string | null;
  lastAccepted: number | null;
}

export interface Triggers {
  autoSync: boolean | null;
  startup: boolean | null;
  preflight: boolean | null;
  reconnect: boolean | null;
  /** 0: periodic import off. */
  periodicSeconds: number | null;
}

export interface OfflineStatus {
  /** The spool exists and could be read. */
  available: boolean;
  error: string | null;
  enabled: boolean | null;
  spool: string | null;
  databaseProject: string | null;
  spoolProject: string | null;
  counts: Counts | null;
  oldestPendingAgeSeconds: number | null;
  storageBytes: number | null;
  storageLimitBytes: number | null;
  snapshot: { present: boolean | null; stale: boolean | null; ageSeconds: number | null } | null;
  sync: SyncMetrics | null;
  triggers: Triggers | null;
  warnings: string[];
}

export function parseStatus(raw: unknown): OfflineStatus | null {
  const f = fields(raw);
  if (!('spool' in f) && !('status' in f) && !('error' in f)) return null;
  const s = f.status && typeof f.status === 'object' ? fields(f.status) : null;
  const snap = f.snapshot && typeof f.snapshot === 'object' ? fields(f.snapshot) : null;
  const sync = f.sync && typeof f.sync === 'object' ? fields(f.sync) : null;
  const trig = f.triggers && typeof f.triggers === 'object' ? fields(f.triggers) : null;
  return {
    available: s !== null,
    error: text(f.error) ?? text(f.statusError),
    enabled: bool(f.enabled),
    spool: text(f.spool),
    databaseProject: text(f.databaseProject),
    spoolProject: s ? text(s.project_id) : null,
    counts: s
      ? {
        pending: count(s.pending),
        pendingIncomplete: count(s.pending_incomplete),
        processing: count(s.processing),
        synced: count(s.synced),
        rejected: count(s.rejected),
        conflicts: count(s.conflicts),
        ignored: count(s.ignored),
      }
      : null,
    oldestPendingAgeSeconds: s ? count(s.oldest_pending_age_seconds) : null,
    storageBytes: s ? count(s.storage_bytes) : null,
    storageLimitBytes: s ? count(s.storage_limit_bytes) : null,
    snapshot: snap || 'snapshotAgeSeconds' in f
      ? { present: snap ? bool(snap.present) : null, stale: snap ? bool(snap.stale) : null, ageSeconds: count(f.snapshotAgeSeconds) }
      : null,
    sync: sync
      ? {
        runs: count(sync.runs),
        failures: count(sync.failures),
        consecutiveFailures: count(sync.consecutive_failures),
        lastAttemptAt: text(sync.last_attempt_at),
        lastSuccessAt: text(sync.last_success_at),
        lastFailureAt: text(sync.last_failure_at),
        lastDurationMs: count(sync.last_duration_ms),
        lastTrigger: text(sync.last_trigger),
        lastOutcome: text(sync.last_outcome),
        lastError: text(sync.last_error),
        lastAccepted: count(fields(sync.last_counts).accepted),
      }
      : null,
    triggers: trig
      ? {
        autoSync: bool(trig.autoSync),
        startup: bool(trig.startup),
        preflight: bool(trig.preflight),
        reconnect: bool(trig.reconnect),
        periodicSeconds: count(trig.periodicSeconds),
      }
      : null,
    warnings: strings(f.configWarnings),
  };
}

export type Health = 'disabled' | 'absent' | 'failing' | 'attention' | 'mismatch' | 'healthy';

/** One word for the state of the spool, worst first. */
export function health(s: OfflineStatus): Health {
  if (s.enabled === false) return 'disabled';
  if (!s.available) return 'absent';
  if (s.spoolProject && s.databaseProject && s.spoolProject !== s.databaseProject) return 'mismatch';
  if ((s.sync?.consecutiveFailures ?? 0) > 0) return 'failing';
  const c = s.counts;
  if (c && ((c.conflicts ?? 0) > 0 || (c.rejected ?? 0) > 0 || (c.processing ?? 0) > 0)) return 'attention';
  return 'healthy';
}

export const HEALTH_TEXT: Record<Health, { label: string; tone: 'ok' | 'warn' | 'danger' | 'info'; icon: string; line: string }> = {
  healthy: { label: 'healthy', tone: 'ok', icon: 'pass', line: 'Nothing waits for a person.' },
  attention: { label: 'needs attention', tone: 'warn', icon: 'warning', line: 'Conflicts, rejected or claimed events wait for a decision.' },
  failing: { label: 'import failing', tone: 'danger', icon: 'error', line: 'The last imports failed; events stay pending until it works again.' },
  mismatch: { label: 'other project', tone: 'danger', icon: 'error', line: 'The spool names another project than this database. Nothing is imported.' },
  absent: { label: 'no spool', tone: 'info', icon: 'circle-large-outline', line: 'No offline events were ever written here. The spool is created when ax first needs it.' },
  disabled: { label: 'off', tone: 'info', icon: 'circle-slash', line: 'Offline persistence is switched off in the settings.' },
};

export function storageShare(s: OfflineStatus): number | null {
  if (s.storageBytes === null || !s.storageLimitBytes) return null;
  return Math.min(1, s.storageBytes / s.storageLimitBytes);
}

// ---------- Events ----------

export const FOLDERS = ['pending', 'processing', 'conflicts', 'rejected', 'synced'] as const;
export type Folder = (typeof FOLDERS)[number];

export interface EventRow {
  eventId: string;
  folder: string;
  eventType: string | null;
  streamId: string | null;
  sequence: number | null;
  createdAt: string | null;
  sizeBytes: number | null;
  ageSeconds: number | null;
  receiptStatus: string | null;
  reason: string | null;
  attempts: number | null;
  projectId: string | null;
  agent: string | null;
  sessionId: string | null;
  turnId: string | null;
  specId: string | null;
  planId: string | null;
  stepId: string | null;
}

export interface Listing {
  folder: string;
  total: number | null;
  matched: number | null;
  scanTruncated: boolean;
  events: EventRow[];
}

function row(raw: unknown): EventRow | null {
  const f = fields(raw);
  const eventId = text(f.event_id);
  if (!eventId) return null;
  return {
    eventId,
    folder: text(f.folder) ?? '',
    eventType: text(f.event_type),
    streamId: text(f.stream_id),
    sequence: count(f.sequence),
    createdAt: text(f.created_at),
    sizeBytes: count(f.size_bytes),
    ageSeconds: count(f.age_seconds),
    receiptStatus: text(f.receipt_status),
    reason: text(f.reason),
    attempts: count(f.attempts),
    projectId: text(f.project_id),
    agent: text(f.agent),
    sessionId: text(f.session_id),
    turnId: text(f.turn_id),
    specId: text(f.spec_id),
    planId: text(f.plan_id),
    stepId: text(f.step_id),
  };
}

export function parseListing(raw: unknown): Listing | null {
  const f = fields(raw);
  // `conflicts` answers wrap the listing.
  const l = 'events' in f ? f : fields(f.conflicts);
  if (!Array.isArray(l.events)) return null;
  const total = count(l.total);
  return {
    folder: text(l.folder) ?? '',
    total,
    matched: count(l.matched) ?? total,
    scanTruncated: l.scan_truncated === true,
    events: l.events.map(row).filter((r): r is EventRow => r !== null),
  };
}

/** The filters of the event list, as the page keeps them. */
export interface EventFilter {
  projectId: string;
  agent: string;
  sessionId: string;
  turnId: string;
  specId: string;
  planId: string;
  stepId: string;
  eventType: string;
  receiptStatus: string;
}

export const EMPTY_FILTER: EventFilter = {
  projectId: '', agent: '', sessionId: '', turnId: '', specId: '', planId: '', stepId: '', eventType: '', receiptStatus: '',
};

export const FILTER_FIELDS: readonly { key: keyof EventFilter; label: string }[] = [
  { key: 'eventType', label: 'Type' },
  { key: 'receiptStatus', label: 'Status' },
  { key: 'agent', label: 'Agent' },
  { key: 'sessionId', label: 'Session' },
  { key: 'turnId', label: 'Turn' },
  { key: 'specId', label: 'Spec' },
  { key: 'planId', label: 'Plan' },
  { key: 'stepId', label: 'Step' },
  { key: 'projectId', label: 'Project' },
];

export const EVENT_TYPES = [
  'memory.created', 'memory.updated', 'memory.deleted', 'decision.recorded', 'lesson.learned',
  'session.started', 'session.updated', 'session.completed', 'turn.started', 'turn.completed', 'turn.failed',
  'spec.created', 'spec.updated', 'plan.created', 'plan.updated', 'plan.step.started', 'plan.step.completed',
  'plan.step.failed', 'plan.step.blocked', 'plan.completed', 'context.updated', 'context.checkpoint',
  'test.result', 'error.recorded',
] as const;

export const RECEIPT_STATUSES = [
  'accepted', 'already_imported', 'deferred', 'conflict', 'rejected', 'unauthorized', 'unsupported_version', 'invalid_project',
] as const;

/** The `filter` argument of `ax_offline list`: only filled fields, trimmed. */
export function filterArgs(filter: EventFilter): Record<string, string> | null {
  const out: Record<string, string> = {};
  for (const { key } of FILTER_FIELDS) {
    const v = filter[key].trim();
    if (v) out[key] = v;
  }
  return Object.keys(out).length ? out : null;
}

export function activeFilters(filter: EventFilter): number {
  return Object.keys(filterArgs(filter) ?? {}).length;
}

/** "3 of 120 match" or "120 events". */
export function listingLine(l: Listing, filtered: boolean): string {
  if (!filtered) return `${shown(l.total)} ${l.total === 1 ? 'event' : 'events'}`;
  const tail = l.scanTruncated ? ' (only the oldest 5,000 were read)' : '';
  return `${shown(l.matched)} of ${shown(l.total)} match${tail}`;
}

// ---------- One event ----------

export interface Inspection {
  eventId: string;
  folder: string;
  contentHash: string | null;
  sizeBytes: number | null;
  envelope: Fields | null;
  payload: unknown;
  payloadKeys: string[];
  payloadWithheld: string | null;
  receipt: Fields | null;
  reason: { code: string; detail: string } | null;
}

export function parseInspection(raw: unknown): Inspection | null {
  const f = fields(raw);
  const eventId = text(f.event_id);
  if (!eventId) return null;
  const receipt = f.receipt && typeof f.receipt === 'object' ? fields(f.receipt) : null;
  // A reason file when there is one; otherwise the receipt's reason, written
  // as `code` or `code: detail` (the engine keeps conflict reasons there).
  const fromReceipt = (): { code: string; detail: string } | null => {
    const r = receipt ? text(receipt.reason) : null;
    if (!r) return null;
    const at = r.indexOf(': ');
    return at < 0 ? { code: r, detail: '' } : { code: r.slice(0, at), detail: r.slice(at + 2) };
  };
  const reason = Array.isArray(f.reason) && typeof f.reason[0] === 'string'
    ? { code: f.reason[0], detail: typeof f.reason[1] === 'string' ? f.reason[1] : '' }
    : fromReceipt();
  return {
    eventId,
    folder: text(f.folder) ?? '',
    contentHash: text(f.content_hash),
    sizeBytes: count(f.size_bytes),
    envelope: f.envelope && typeof f.envelope === 'object' ? fields(f.envelope) : null,
    payload: f.payload ?? null,
    payloadKeys: strings(f.payload_keys),
    payloadWithheld: text(f.payload_withheld),
    receipt,
    reason,
  };
}

const REASONS: Record<string, string> = {
  destructive_change_needs_review: 'A delete waits until a person authorizes exactly this event.',
  memory_not_found: 'The memory it changes does not exist (any more).',
  memory_id_taken: 'A memory with this id already exists with other content.',
  stale_revision: 'Written against an older revision than ax has now.',
  unreadable_revision: 'The revision it was written against cannot be read.',
  turn_belongs_to_another_session: 'The turn belongs to another session.',
  missing_session_id: 'It needs a session id and has none.',
  missing_turn_id: 'It needs a turn id and has none.',
  project_identity_unresolved: 'The spool does not know its project yet.',
  project_unresolved: 'The spool does not know its project yet.',
  project_mismatch: 'The spool names another project.',
  invalid_envelope: 'The file is not a valid event.',
  invalid_payload: 'The payload is missing fields or has wrong ones.',
  invalid_project: 'The event names another project.',
  malformed_json: 'The file is not valid JSON.',
  unsupported_version: 'Written by a newer ax; this one cannot read it.',
  unsupported_event_type: 'This ax does not know the event type.',
  credential_detected: 'The payload holds what looks like a credential.',
  too_large: 'Larger than the configured event limit.',
  unsafe_path: 'A symbolic link or not a regular file.',
  event_id_reused: 'An event with this id exists with other content.',
  dependency_pending: 'An event it depends on has not been imported yet.',
  dependency_cycle: 'Its dependencies form a cycle.',
  importer_unavailable: 'The ax store could not be reached.',
  remote_unreachable: 'The remote ax could not be reached.',
  no_remote_receipt: 'The remote did not confirm these exact bytes.',
  dismissed: 'A person dismissed it.',
};

/** A reason code in plain words; the code itself when it is new. */
export function reasonText(code: string | null): string {
  if (!code) return '';
  return REASONS[code] ?? code.replace(/_/g, ' ');
}

/** Applying a destructive event is a person's decision, made on the server's machine. */
export function applyCommand(eventId: string): string {
  return `ax offline resolve ${eventId} --apply --yes --note "<why>"`;
}

/** Only these can be applied by a person (SPEC.md section 5.4). */
export function isDestructive(eventType: string | null): boolean {
  return eventType === 'memory.deleted';
}

// ---------- Recovery answers ----------

/** One line for the answer of sync, validate, retry, resolve or prune. */
export function actionLine(action: string, raw: unknown): string {
  const f = fields(raw);
  switch (action) {
    case 'sync': {
      const i = fields(f.import);
      const status = text(i.status);
      if (status === 'disabled') return 'Offline import is switched off.';
      if (status === 'no_spool') return 'There is no spool: nothing to import.';
      if (status === 'idle') return 'Nothing was waiting.';
      if (status === 'project_mismatch') return 'Not imported: the spool names another project.';
      const parts = [
        `${shown(count(i.accepted))} imported`,
        `${shown(count(i.alreadyImported))} already there`,
        `${shown(count(i.deferred))} deferred`,
        `${shown(count(i.conflicts))} conflicts`,
        `${shown(count(i.rejected))} rejected`,
      ];
      const head = status === 'partial' ? 'Partly done (time budget): ' : status === 'store_unavailable' ? 'Stopped, the store failed: ' : '';
      return head + parts.join(', ') + '.';
    }
    case 'validate': {
      const checked = count(f.checked);
      const invalid = count(f.invalid);
      return invalid ? `${shown(checked)} checked, ${shown(invalid)} invalid. Nothing was moved.` : `${shown(checked)} checked, all valid. Nothing was moved.`;
    }
    case 'retry': {
      const n = list(f.retried).length;
      return `${n} ${n === 1 ? 'event is' : 'events are'} back in pending.`;
    }
    case 'resolve': {
      const to = text(f.to);
      return to ? `Moved from ${text(f.from) ?? '?'} to ${to}; recorded in the audit trail.` : 'Done.';
    }
    case 'prune': {
      const n = list(f.pruned).length;
      return f.dryRun === true
        ? `${n} acknowledged ${n === 1 ? 'event' : 'events'} past retention would be deleted.`
        : `${n} acknowledged ${n === 1 ? 'event' : 'events'} past retention deleted.`;
    }
    default:
      return 'Done.';
  }
}

export interface Finding {
  level: 'error' | 'warn' | 'info';
  code: string;
  detail: string;
}

export function parseFindings(raw: unknown): Finding[] {
  return list(fields(raw).findings).flatMap((v) => {
    const f = fields(v);
    const level = f.level === 'error' || f.level === 'warn' ? f.level : 'info';
    const code = text(f.code);
    return code ? [{ level, code, detail: text(f.detail) ?? '' }] : [];
  });
}

export interface AuditEntry {
  eventId: string;
  action: string;
  from: string | null;
  to: string | null;
  actor: string | null;
  note: string | null;
  at: string | null;
}

export function parseAudit(raw: unknown): AuditEntry[] {
  return list(fields(raw).resolutions).flatMap((v) => {
    const f = fields(v);
    const eventId = text(f.event_id);
    const action = text(f.action);
    return eventId && action
      ? [{ eventId, action, from: text(f.from), to: text(f.to), actor: text(f.actor), note: text(f.note), at: text(f.at) }]
      : [];
  });
}

// ---------- Remote clients ----------

export interface Client {
  clientId: string;
  label: string | null;
  /** RECENT or LAST_KNOWN, as the server says. */
  state: string;
  ageSeconds: number | null;
  reportedAt: string | null;
  uploads: number | null;
  pending: number | null;
  processing: number | null;
  conflicts: number | null;
  rejected: number | null;
  oldestPendingAgeSeconds: number | null;
}

export function parseClients(raw: unknown): Client[] | null {
  const f = fields(raw);
  if (!Array.isArray(f.clients)) return null;
  return f.clients.flatMap((v) => {
    const c = fields(v);
    const clientId = text(c.client_id);
    if (!clientId) return [];
    return [{
      clientId,
      label: text(c.label),
      state: c.state === 'RECENT' ? 'RECENT' : 'LAST_KNOWN',
      ageSeconds: count(c.age_seconds),
      reportedAt: text(c.reported_at),
      uploads: count(c.uploads),
      pending: count(c.pending),
      processing: count(c.processing),
      conflicts: count(c.conflicts),
      rejected: count(c.rejected),
      oldestPendingAgeSeconds: count(c.oldest_pending_age_seconds),
    }];
  });
}

/**
 * The sum of a count over clients, or `null` when one of them did not say:
 * a total that silently skips an unknown would read as a real number.
 */
export function clientTotal(clients: readonly Client[], key: 'pending' | 'conflicts' | 'rejected'): number | null {
  let total = 0;
  for (const c of clients) {
    const v = c[key];
    if (v === null) return null;
    total += v;
  }
  return total;
}

// ---------- Settings ----------

export type SettingKind =
  | { type: 'bool' }
  | { type: 'number'; min: number; max: number; zeroOff?: boolean; unit?: string };

export interface SettingDef {
  key: string;
  label: string;
  hint: string;
  kind: SettingKind;
  group: 'import' | 'retention' | 'limits';
}

/** The ranges match `crates/ax-offline/src/config.rs`; the server checks again. */
export const SETTINGS: readonly SettingDef[] = [
  { key: 'enabled', label: 'Offline persistence', hint: 'Off stops writing and importing offline events. Off in the user file wins.', kind: { type: 'bool' }, group: 'import' },
  { key: 'auto_sync', label: 'Import automatically', hint: 'Off leaves events for a manual import.', kind: { type: 'bool' }, group: 'import' },
  { key: 'sync_on_startup', label: 'At startup', hint: 'When the MCP server starts.', kind: { type: 'bool' }, group: 'import' },
  { key: 'sync_on_preflight', label: 'In preflight', hint: 'A small, time-boxed import at the start of a turn.', kind: { type: 'bool' }, group: 'import' },
  { key: 'sync_on_reconnect', label: 'On reconnect', hint: 'When ax works again after a failure.', kind: { type: 'bool' }, group: 'import' },
  { key: 'sync_interval_seconds', label: 'Every', hint: '0 switches the periodic import off.', kind: { type: 'number', min: 5, max: 86_400, zeroOff: true, unit: 's' }, group: 'import' },
  { key: 'preflight_budget_ms', label: 'Preflight time budget', hint: 'Time a preflight may spend importing.', kind: { type: 'number', min: 1, max: 5_000, unit: 'ms' }, group: 'import' },
  { key: 'preflight_max_events', label: 'Preflight events', hint: 'Events a preflight imports at most.', kind: { type: 'number', min: 1, max: 1_000 }, group: 'import' },
  { key: 'archive_synced_events', label: 'Keep imported events', hint: 'Off deletes acknowledged events right after an import.', kind: { type: 'bool' }, group: 'retention' },
  { key: 'retention_days', label: 'Retention', hint: 'Days imported events are kept.', kind: { type: 'number', min: 0, max: 3_650, unit: 'days' }, group: 'retention' },
  { key: 'export_context_snapshots', label: 'Context snapshot', hint: 'What an agent needs to keep working without ax.', kind: { type: 'bool' }, group: 'retention' },
  { key: 'max_storage_mb', label: 'Storage limit', hint: 'The smaller of project and user wins.', kind: { type: 'number', min: 1, max: 10_240, unit: 'MB' }, group: 'limits' },
  { key: 'max_event_size_bytes', label: 'Event size limit', hint: 'The smaller of project and user wins.', kind: { type: 'number', min: 1024, max: 16 * 1024 * 1024, unit: 'bytes' }, group: 'limits' },
  { key: 'max_batch_size', label: 'Batch size', hint: 'Events one import reads at a time.', kind: { type: 'number', min: 1, max: 10_000 }, group: 'limits' },
];

export interface OfflineSettings {
  effective: Fields;
  project: Fields;
  userKeys: string[];
  warnings: string[];
  projectFile: string | null;
}

export function parseSettings(raw: unknown): OfflineSettings | null {
  const f = fields(raw);
  if (!f.effective || typeof f.effective !== 'object') return null;
  return {
    effective: fields(f.effective),
    project: fields(f.project),
    userKeys: strings(f.userKeys),
    warnings: strings(f.warnings),
    projectFile: text(f.projectFile),
  };
}

/** The value typed for a number setting, or why it cannot be saved. */
export function checkNumber(def: SettingDef, raw: string): { value: number } | { error: string } {
  if (def.kind.type !== 'number') return { error: 'not a number setting' };
  const { min, max, zeroOff } = def.kind;
  const t = raw.trim();
  if (!/^\d+$/.test(t)) return { error: 'A whole number' };
  const n = Number(t);
  if (n === 0 && zeroOff) return { value: 0 };
  if (n < min || n > max) return { error: zeroOff ? `0 (off) or ${min.toLocaleString('en-US')} to ${max.toLocaleString('en-US')}` : `${min.toLocaleString('en-US')} to ${max.toLocaleString('en-US')}` };
  return { value: n };
}

/** Only the keys whose value differs from what is in force. */
export function settingsPatch(effective: Fields, edits: Record<string, unknown>): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(edits)) {
    if (effective[key] !== value) out[key] = value;
  }
  return out;
}

// ---------- Diagnostics ----------

/** Keys never written into an exported diagnostics file. */
const SECRET_KEYS = new Set(['payload', 'body', 'events', 'key', 'token', 'secret', 'password', 'authorization']);

/** A copy of `value` without payloads or anything named like a credential. */
export function redact(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(redact);
  if (value && typeof value === 'object') {
    const out: Fields = {};
    for (const [k, v] of Object.entries(value as Fields)) {
      out[k] = SECRET_KEYS.has(k.toLowerCase()) ? '[withheld]' : redact(v);
    }
    return out;
  }
  return value;
}

/** The file "Export diagnostics" saves: status, findings, conflicts, audit, clients and settings, redacted. */
export function diagnostics(parts: Record<string, unknown>, at: Date): Fields {
  return redact({ kind: 'ax.offline.diagnostics', exportedAt: at.toISOString(), ...parts }) as Fields;
}
