// What the Learned memory pages know without React (P13 decision 8). The pages
// read `ax_learned_memory`, and the Overview also reads `ax_capabilities` and,
// for an admin, `ax_settings`. Every state they show comes from those answers:
// nothing here assumes a part is on or off when the server does not say so.
//
// - Deferred parts (decision 3) come only from `deferredSections` of
//   `ax_capabilities`. They are rows on the Overview, never pages or views.
// - Derived records are labelled "derived (advisory)" with their lineage, and
//   dataset answers "generated" with their evidence ids (ADR-004). Nothing is
//   labelled as verified evidence.
// - Every write (resolve, the training plan and start, cancel) needs the admin
//   grant; without it the button is disabled and says why. The server still
//   refuses the call (T7).
// - Training start (decision 7, OD-35 answer 6) is enabled only while the
//   training gate is open and after a dry-run plan that was not refused.

/** The tool every Learned memory page reads. */
export const LEARNED_TOOL = 'ax_learned_memory';
/** Discovery: component states and the deferred sections. */
export const DISCOVERY_TOOL = 'ax_capabilities';
/** Settings: `status.modules` (admin only). */
export const SETTINGS_TOOL = 'ax_settings';

export type LearnedViewId = 'overview' | 'knowledge' | 'conflicts' | 'datasets' | 'training' | 'evaluations';

export interface LearnedView {
  id: LearnedViewId;
  /** The page title. */
  label: string;
  /** One line under the title. */
  about: string;
}

/** One view per page of the Learned memory group, in sidebar order. */
export const LEARNED_VIEWS: readonly LearnedView[] = [
  { id: 'overview', label: 'Learned memory', about: 'Whether learned memory is on and why, what the store holds, and which parts are deferred.' },
  { id: 'knowledge', label: 'Knowledge', about: 'Derived records, advisory only, each with its lineage to the source records.' },
  { id: 'conflicts', label: 'Conflicts', about: 'Records that disagree, and how they were resolved.' },
  { id: 'datasets', label: 'Datasets', about: 'Generated datasets with their manifest, quality report and evidence.' },
  { id: 'training', label: 'Training', about: 'Training jobs with progress, time used, checkpoints and failures.' },
  { id: 'evaluations', label: 'Evaluations', about: 'Stored evaluations, read only.' },
];

export function learnedViewOf(id: string): LearnedView | undefined {
  return LEARNED_VIEWS.find((view) => view.id === id);
}

// ---- reading answers ----

type Obj = Record<string, unknown>;

const isRecord = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v);
const obj = (v: unknown): Obj => (isRecord(v) ? v : {});
const str = (v: unknown): string | null => (typeof v === 'string' && v !== '' ? v : null);
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
const bool = (v: unknown): boolean | null => (typeof v === 'boolean' ? v : null);
const strings = (v: unknown): string[] => (Array.isArray(v) ? v.filter((s): s is string => typeof s === 'string' && s !== '') : []);
const records = (v: unknown): Obj[] => (Array.isArray(v) ? v.filter(isRecord) : []);

/** `status.modules` of an `ax_settings` answer, or an empty object. */
function modulesOf(settings: unknown): Obj {
  return obj(obj(obj(settings).status).modules);
}

/** A time from Unix milliseconds or an ISO text, as `YYYY-MM-DD HH:MM` UTC; null when absent. */
export function when(value: unknown): string | null {
  const ms = typeof value === 'number' ? value : typeof value === 'string' ? Date.parse(value) : Number.NaN;
  if (!Number.isFinite(ms)) return null;
  const iso = new Date(ms).toISOString();
  return `${iso.slice(0, 10)} ${iso.slice(11, 16)} UTC`;
}

/** Seconds as `1h 2m`, `3m 4s` or `5.0s`; null when absent. */
export function duration(seconds: unknown): string | null {
  const s = num(seconds);
  if (s === null || s < 0) return null;
  if (s < 60) return `${s.toFixed(1)}s`;
  const whole = Math.round(s);
  const h = Math.floor(whole / 3600);
  const m = Math.floor((whole % 3600) / 60);
  const rest = whole % 60;
  return h > 0 ? `${h}h ${m}m` : `${m}m ${rest}s`;
}

/** A name such as `not_measured` as words: `not measured`. */
export const words = (name: string): string => name.replace(/_/g, ' ');

// ---- states ----

/** On, off or unknown: unknown when the server did not say. */
export type OnOff = boolean | null;

export function onOffLabel(state: OnOff): 'On' | 'Off' | 'Unknown' {
  return state === true ? 'On' : state === false ? 'Off' : 'Unknown';
}

export interface Gate {
  enabled: OnOff;
  reason: string | null;
}

export interface CountRow {
  status: string;
  count: number;
}

export interface Fact {
  label: string;
  value: string;
}

export interface Overview {
  learned: Gate;
  training: Gate;
  /** Store counts; null without a store. */
  counts: CountRow[] | null;
  trainingEligible: number | null;
  openConflicts: number | null;
  nearDuplicates: number | null;
  /** Records this caller may not read. */
  hidden: number;
  lastRun: Fact[];
  limits: Fact[];
  /** The resolved `memoryProviders` (admin only); null when the server did not say. */
  providers: { enabled: OnOff; kinds: string[]; order: string[]; timeoutMs: number | null } | null;
  hardware: Fact[];
  /** Why there is no store. */
  note: string | null;
  warnings: string[];
}

/**
 * The Overview from the answers of `status` and `hardware` of
 * `ax_learned_memory`, `ax_capabilities` and `ax_settings`. Any of them may be
 * null (refused, or an older server): a state it would have given is unknown.
 */
export function overviewOf(status: unknown, hardware: unknown, discovery: unknown, settings: unknown): Overview {
  const s = obj(status);
  const h = obj(hardware);
  const config = obj(obj(discovery).config);
  const module = obj(modulesOf(settings).learnedMemory);
  const moduleTraining = obj(module.training);
  const learnedCap = capabilityRow(discovery, LEARNED_TOOL);

  const learned: Gate = {
    enabled: bool(module.enabled) ?? bool(s.enabled) ?? bool(h.learned_memory_enabled) ?? bool(config.learnedMemory),
    reason: str(module.reason) ?? (learnedCap?.state === 'disabled' ? learnedCap.reason : null),
  };
  const training: Gate = {
    enabled: bool(moduleTraining.enabled) ?? bool(h.training_enabled) ?? bool(config.training),
    reason: str(moduleTraining.reason) ?? str(h.training_off_reason) ?? str(config.trainingOffReason),
  };

  const summary = isRecord(s.summary) ? s.summary : null;
  const counts = summary
    ? Object.entries(obj(summary.records_by_status))
        .filter((entry): entry is [string, number] => typeof entry[1] === 'number')
        .map(([name, count]) => ({ status: name, count }))
    : null;
  const run = summary && isRecord(summary.last_run) ? summary.last_run : null;
  const lastRun: Fact[] = run
    ? facts([
        ['Run', str(run.run_id)],
        ['State', str(run.state) && words(String(run.state))],
        ['Dry run', yesNo(run.dry_run)],
        ['Started', when(run.started_at_ms)],
        ['Finished', when(run.finished_at_ms)],
      ])
    : [];
  const limits = obj(s.limits);
  const providersRaw = isRecord(module.providers) ? module.providers : null;
  const machine = obj(h.hardware);
  const support = records(h.support).map((m) => {
    const method = str(m.method) ?? 'method';
    return m.state === 'supported' ? `${method} supported` : `${method} unsupported`;
  });

  return {
    learned,
    training,
    counts,
    trainingEligible: summary ? num(summary.training_eligible) : null,
    openConflicts: summary ? num(summary.open_conflicts) : null,
    nearDuplicates: summary ? num(summary.near_duplicates) : null,
    hidden: num(s.hidden_records) ?? 0,
    lastRun,
    limits: facts([
      ['Most records', count(limits.max_records)],
      ['Largest store', bytes(limits.max_database_bytes)],
      ['Invalidated kept (days)', count(limits.invalidated_retention_days)],
      ['Batch size', count(limits.batch_size)],
    ]),
    providers: providersRaw
      ? { enabled: bool(providersRaw.enabled), kinds: strings(providersRaw.kinds), order: strings(providersRaw.order), timeoutMs: num(providersRaw.timeoutMs) }
      : null,
    hardware: facts([
      ['System', [str(machine.os), str(machine.arch)].filter(Boolean).join(' ') || null],
      ['CPU cores', count(machine.cpu_cores)],
      ['Memory', num(machine.total_memory_mb) === null ? null : `${count(machine.total_memory_mb)} MiB`],
      ['GPUs', Array.isArray(machine.nvidia_gpus) ? String(machine.nvidia_gpus.length) : null],
      ['Methods', support.length > 0 ? support.join(', ') : null],
      ['Base models', strings(h.base_models).join(', ') || null],
    ]),
    note: str(s.note),
    warnings: [...strings(s.warnings), ...strings(module.warnings), ...strings(h.warnings)].filter((w, i, all) => all.indexOf(w) === i),
  };
}

function facts(pairs: readonly (readonly [string, string | null | false | undefined])[]): Fact[] {
  return pairs.filter((p): p is readonly [string, string] => typeof p[1] === 'string' && p[1] !== '').map(([label, value]) => ({ label, value }));
}

function yesNo(v: unknown): string | null {
  return v === true ? 'yes' : v === false ? 'no' : null;
}

function count(v: unknown): string | null {
  const n = num(v);
  return n === null ? null : n.toLocaleString('en-US');
}

function bytes(v: unknown): string | null {
  const n = num(v);
  if (n === null) return null;
  if (n >= 1024 * 1024 * 1024) return `${(n / (1024 * 1024 * 1024)).toFixed(1)} GiB`;
  if (n >= 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(1)} MiB`;
  return `${n.toLocaleString('en-US')} bytes`;
}

// ---- deferred sections and components ----

export interface DeferredRow {
  id: string;
  title: string;
  step: string;
  reason: string;
  operations: string[];
}

/**
 * The deferred AX Admin sections, from `deferredSections` of an
 * `ax_capabilities` answer only. There is no list of them here: an older
 * server without the field gives none.
 */
export function deferredRowsOf(discovery: unknown): DeferredRow[] {
  return records(obj(discovery).deferredSections)
    .filter((row) => row.state === 'deferred')
    .flatMap((row) => {
      const id = str(row.id);
      const title = str(row.title);
      if (!id || !title) return [];
      return [{ id, title, step: str(row.step) ?? '—', reason: str(row.reason) ?? str(row.message) ?? '', operations: strings(row.operations) }];
    });
}

export type ComponentState = 'on' | 'off' | 'unavailable' | 'deferred' | 'unknown';

export interface Component {
  id: string;
  label: string;
  state: ComponentState;
  /** Why, or what the state means, from the server. */
  detail: string | null;
  /** A deferred section (from `deferredSections`), not a built part. */
  deferred: boolean;
}

export const COMPONENT_STATE_LABEL: Readonly<Record<ComponentState, string>> = {
  on: 'On',
  off: 'Off',
  unavailable: 'Unavailable',
  deferred: 'Deferred',
  unknown: 'Unknown',
};

function capabilityRow(discovery: unknown, id: string): { state: string; reason: string | null } | null {
  const row = records(obj(discovery).capabilities).find((r) => r.id === id);
  const state = row ? str(row.state) : null;
  return row && state ? { state, reason: str(row.reason) } : null;
}

/** A discovery state as a component state. `available` means the capability can be called. */
function fromCapability(discovery: unknown, id: string): { state: ComponentState; detail: string | null } {
  const row = capabilityRow(discovery, id);
  if (!row) return { state: 'unknown', detail: null };
  switch (row.state) {
    case 'available': return { state: 'on', detail: row.reason ?? 'available' };
    case 'disabled': return { state: 'off', detail: row.reason };
    case 'deferred': return { state: 'deferred', detail: row.reason };
    default: return { state: 'unavailable', detail: row.reason ?? words(row.state) };
  }
}

function fromOnOff(on: OnOff, reason: string | null): { state: ComponentState; detail: string | null } {
  return { state: on === true ? 'on' : on === false ? 'off' : 'unknown', detail: reason };
}

/**
 * The components panel (decision 8): the optional parts and whether each is on,
 * off, unavailable or deferred, from `status.modules` of `ax_settings` and from
 * `ax_capabilities` only, followed by the deferred sections. A part neither
 * answer covers is unknown.
 */
export function componentsOf(discovery: unknown, settings: unknown): Component[] {
  const modules = modulesOf(settings);
  const learned = obj(modules.learnedMemory);
  const training = obj(learned.training);
  const providers = isRecord(learned.providers) ? learned.providers : null;
  const orchestration = isRecord(modules.orchestration) ? modules.orchestration : null;
  const config = obj(obj(discovery).config);

  const layerOn = providers ? bool(providers.enabled) : null;
  const order = providers ? strings(providers.order) : [];
  const parts: [string, string, { state: ComponentState; detail: string | null }][] = [
    ['providers', 'Memory provider layer', fromOnOff(layerOn, layerOn === true ? 'also routes recall' : null)],
    ['learned', 'Learned memory', fromOnOff(bool(learned.enabled) ?? bool(config.learnedMemory), str(learned.reason))],
    ['training', 'Training', fromOnOff(bool(training.enabled) ?? bool(config.training), str(training.reason) ?? str(config.trainingOffReason))],
    ['routing', 'Recall routing (non-learned)', fromOnOff(layerOn, order.length > 0 ? `order: ${order.join(' > ')}` : null)],
    ['orchestration', 'Agent orchestration', orchestration
      ? orchestration.builtIn === false
        ? { state: 'unavailable', detail: str(orchestration.reason) ?? 'not built in' }
        : fromOnOff(bool(orchestration.enabled), str(orchestration.reason))
      : fromCapability(discovery, 'ax_orchestration')],
    ['intelligence', 'AX Intelligence', fromCapability(discovery, 'ax_intelligence')],
    ['offline', 'Offline import', capabilityRow(discovery, 'ax_offline')?.state === 'available' && bool(config.offlineSync) !== null
      ? fromOnOff(bool(config.offlineSync), null)
      : fromCapability(discovery, 'ax_offline')],
    ['replication', 'Replication', fromCapability(discovery, 'ax_replication')],
  ];
  const built: Component[] = parts.map(([id, label, { state, detail }]) => ({ id, label, state, detail, deferred: false }));
  const deferred: Component[] = deferredRowsOf(discovery).map((row) => ({
    id: row.id,
    label: row.title,
    state: 'deferred',
    detail: `${row.step}: ${row.reason}`,
    deferred: true,
  }));
  return [...built, ...deferred];
}

// ---- learned versus verified ----

export interface ClaimLabel {
  kind: 'derived' | 'generated';
  /** The visible label. */
  text: string;
  /** What it means; also the accessible description. */
  about: string;
}

export function derivedLabel(sources: number): ClaimLabel {
  return {
    kind: 'derived',
    text: 'Derived (advisory)',
    about: `Consolidated from ${sources} source ${sources === 1 ? 'record' : 'records'}. Advisory, not verified evidence.`,
  };
}

export function generatedLabel(evidence: number): ClaimLabel {
  return {
    kind: 'generated',
    text: 'Generated',
    about: `Generated from ${evidence} evidence ${evidence === 1 ? 'record' : 'records'}. Not verified evidence.`,
  };
}

// ---- knowledge ----

export const KNOWLEDGE_STATUSES = ['active', 'stale', 'conflicted', 'invalidated', 'quarantined'] as const;
export const KNOWLEDGE_TYPES = ['decision', 'architecture_decision', 'convention', 'lesson', 'bug_fix', 'policy', 'specification'] as const;
export const DEFAULT_PAGE_SIZE = 50;

export interface ListFilter {
  status: string;
  type: string;
  after: string | null;
  limit?: number;
}

/** Arguments of a `list` call; an empty filter is left out. */
export function listArgs(filter: ListFilter): Record<string, unknown> {
  return {
    action: 'list',
    ...(filter.status ? { status: filter.status } : {}),
    ...(filter.type ? { type: filter.type } : {}),
    ...(filter.after ? { after: filter.after } : {}),
    limit: filter.limit ?? DEFAULT_PAGE_SIZE,
  };
}

export interface RecordRow {
  id: string;
  type: string;
  status: string;
  /** How the sources were checked; never a claim that the record is verified. */
  sourceCheck: string;
  trainingEligible: boolean | null;
  /** Null for an invalidated or quarantined record, which keeps no text. */
  statement: string | null;
  statusReason: string | null;
  sources: string[];
  createdAt: string | null;
  validUntil: string | null;
  label: ClaimLabel;
}

export function recordOf(raw: unknown): RecordRow | null {
  const r = obj(raw);
  const id = str(r.knowledge_id);
  if (!id) return null;
  const sources = strings(r.source_ids);
  return {
    id,
    type: str(r.knowledge_type) ?? '—',
    status: str(r.status) ?? '—',
    sourceCheck: str(r.verification_status) ?? '—',
    trainingEligible: bool(r.training_eligible),
    statement: str(r.statement),
    statusReason: str(r.status_reason),
    sources,
    createdAt: when(r.created_at),
    validUntil: when(r.valid_until),
    label: derivedLabel(sources.length),
  };
}

export interface KnowledgePage {
  records: RecordRow[];
  /** The `after` of the next page; null on the last page. */
  next: string | null;
  hidden: number;
}

export function knowledgePageOf(raw: unknown): KnowledgePage {
  const r = obj(raw);
  return {
    records: records(r.records).map(recordOf).filter((x): x is RecordRow => x !== null),
    next: str(r.next),
    hidden: num(r.hidden) ?? 0,
  };
}

export interface LineageRow {
  source: string;
  revision: string | null;
  observedAt: string | null;
}

export interface RecordDetail {
  record: RecordRow;
  lineage: LineageRow[];
  conflicts: ConflictRow[];
  nearDuplicates: { other: string; similarity: number | null }[];
}

/** The answer of `show`: one record with its lineage to the source records. */
export function recordDetailOf(raw: unknown): RecordDetail | null {
  const r = obj(raw);
  const record = recordOf(r.record);
  if (!record) return null;
  return {
    record,
    lineage: records(r.lineage).map((entry) => {
      const source = obj(entry.source);
      const kind = str(source.kind);
      const id = str(source.id);
      return { source: kind && id ? `${kind}:${id}` : id ?? '—', revision: str(entry.source_revision), observedAt: when(entry.observed_at_ms) };
    }),
    conflicts: records(r.conflicts).map(conflictOf).filter((x): x is ConflictRow => x !== null),
    nearDuplicates: records(r.near_duplicates).map((d) => ({
      other: (d.knowledge_a === record.id ? str(d.knowledge_b) : str(d.knowledge_a)) ?? '—',
      similarity: num(d.similarity),
    })),
  };
}

// ---- conflicts ----

export interface ConflictRow {
  id: string;
  a: string;
  b: string;
  reason: string;
  state: string;
  createdAt: string | null;
  resolvedAt: string | null;
  resolution: string | null;
}

function conflictOf(raw: Obj): ConflictRow | null {
  const id = str(raw.conflict_id);
  if (!id) return null;
  return {
    id,
    a: str(raw.knowledge_a) ?? '—',
    b: str(raw.knowledge_b) ?? '—',
    reason: str(raw.reason) ?? '—',
    state: str(raw.state) ?? '—',
    createdAt: when(raw.created_at_ms),
    resolvedAt: when(raw.resolved_at_ms),
    resolution: str(raw.resolution),
  };
}

export function conflictsOf(raw: unknown): ConflictRow[] {
  return records(obj(raw).conflicts).map(conflictOf).filter((x): x is ConflictRow => x !== null);
}

export function resolveArgs(conflictId: string, resolution: string): Record<string, unknown> {
  return { action: 'resolve', conflictId, resolution: resolution.trim() };
}

// ---- datasets ----

export interface DatasetRow {
  version: string;
  state: string;
  items: number | null;
  createdAt: string | null;
  revokedReason: string | null;
  manifestPresent: boolean | null;
}

export function datasetsOf(raw: unknown): { datasets: DatasetRow[]; hidden: number } {
  const r = obj(raw);
  return {
    datasets: records(r.datasets).flatMap((d) => {
      const version = str(d.dataset_version);
      return version
        ? [{ version, state: str(d.state) ?? '—', items: num(d.item_count), createdAt: when(d.created_at_ms), revokedReason: str(d.revoked_reason), manifestPresent: bool(d.manifest_present) }]
        : [];
    }),
    hidden: num(r.hidden) ?? 0,
  };
}

/** Items `dataset_show` is asked for. */
export const DATASET_ITEMS = 20;

export function datasetShowArgs(version: string): Record<string, unknown> {
  return { action: 'dataset_show', version, items: DATASET_ITEMS };
}

export interface ItemRow {
  id: string;
  partition: string;
  category: string;
  answerKind: string;
  question: string;
  answer: string;
  evidence: string[];
  label: ClaimLabel;
}

export interface DatasetDetail {
  version: string;
  state: string;
  manifest: Fact[];
  manifestError: string | null;
  /** The quality report and build counts, flattened to one level. */
  quality: Fact[];
  items: ItemRow[];
  withheld: number;
  itemsNote: string | null;
}

/** Scalars of a JSON object as facts, one level of nesting as `a.b`. */
function flatFacts(value: unknown, prefix = '', depth = 0): Fact[] {
  return Object.entries(obj(value)).flatMap(([key, v]): Fact[] => {
    const label = prefix ? `${prefix}.${key}` : key;
    if (typeof v === 'number') return [{ label: words(label), value: v.toLocaleString('en-US') }];
    if (typeof v === 'string' || typeof v === 'boolean') return [{ label: words(label), value: String(v) }];
    if (isRecord(v) && depth < 1) return flatFacts(v, label, depth + 1);
    return [];
  });
}

export function datasetDetailOf(raw: unknown): DatasetDetail | null {
  const r = obj(raw);
  const version = str(r.dataset_version);
  if (!version) return null;
  const state = obj(r.state);
  const m = isRecord(r.manifest) ? r.manifest : null;
  return {
    version,
    state: str(state.state) ?? '—',
    manifest: m
      ? facts([
          ['Items', count(m.item_count)],
          ['Created', when(m.created_at_ms)],
          ['Highest classification', str(m.max_classification)],
          ['Project wide', yesNo(m.project_wide)],
          ['May transfer', yesNo(m.may_transfer)],
          ['Generators', strings(m.generator_revisions).join(', ') || null],
          ['Not deterministic', strings(m.nondeterminism).join(', ') || null],
        ])
      : [],
    manifestError: str(r.manifest_error),
    quality: flatFacts(r.build_summary),
    items: records(r.items).flatMap((item) => {
      const id = str(item.reflection_id);
      if (!id) return [];
      const evidence = strings(item.evidence_ids);
      return [{
        id,
        partition: str(item.partition) ?? '—',
        category: str(item.category) ?? '—',
        answerKind: str(item.answer_kind) ?? '—',
        question: str(item.question) ?? '',
        answer: str(item.answer) ?? '',
        evidence,
        label: generatedLabel(evidence.length),
      }];
    }),
    withheld: num(r.items_withheld) ?? 0,
    itemsNote: str(r.items_note),
  };
}

// ---- training ----

export interface JobRow {
  id: string;
  state: string;
  attempt: number | null;
  dataset: string | null;
  model: string | null;
  method: string | null;
  /** 0–100, when the trainer reported a total. */
  percent: number | null;
  progress: string | null;
  cpu: string | null;
  wall: string | null;
  checkpoint: string | null;
  /** The failure reason name only: the trainer's own text is never shown. */
  failure: string | null;
  createdAt: string | null;
  startedAt: string | null;
  finishedAt: string | null;
  metrics: Fact[];
}

export interface EventRow {
  seq: number;
  kind: string;
  change: string | null;
  attempt: number | null;
  at: string | null;
}

export interface TrainingStatus {
  gate: Gate;
  jobs: JobRow[];
  events: EventRow[];
  omitted: number;
}

function jobOf(raw: Obj): JobRow | null {
  const id = str(raw.job_id);
  if (!id) return null;
  const step = num(raw.progress_step);
  const total = num(raw.progress_total);
  const percent = step !== null && total !== null && total > 0 ? Math.min(100, Math.round((step / total) * 100)) : null;
  const checkpointStep = num(raw.last_checkpoint_step);
  const checkpoint = str(raw.last_checkpoint);
  return {
    id,
    state: str(raw.state) ?? '—',
    attempt: num(raw.attempt),
    dataset: str(raw.dataset_version),
    model: str(raw.base_model_id),
    method: str(raw.method),
    percent,
    progress: step === null ? null : total === null ? `step ${step}` : `${step} of ${total}`,
    cpu: duration(raw.cpu_seconds),
    wall: duration(raw.wall_seconds),
    checkpoint: checkpoint ? (checkpointStep === null ? checkpoint : `${checkpoint} (step ${checkpointStep})`) : null,
    failure: str(raw.failure_reason),
    createdAt: when(raw.created_at_ms),
    startedAt: when(raw.started_at_ms),
    finishedAt: when(raw.finished_at_ms),
    metrics: Object.entries(obj(raw.metrics))
      .filter((e): e is [string, number] => typeof e[1] === 'number')
      .map(([label, value]) => ({ label, value: String(Number(value.toFixed(4))) })),
  };
}

/** The answer of `train_status`: the training gate as the server reads it, jobs and, for one job, its events. */
export function trainingOf(raw: unknown): TrainingStatus {
  const r = obj(raw);
  return {
    gate: { enabled: bool(r.training_enabled), reason: str(r.training_off_reason) },
    jobs: records(r.jobs).map(jobOf).filter((x): x is JobRow => x !== null),
    events: records(r.events).flatMap((e) => {
      const seq = num(e.seq);
      const kind = str(e.kind);
      if (seq === null || !kind) return [];
      const from = str(e.from_state);
      const to = str(e.to_state);
      // The event detail can carry trainer output; only the kind and states are shown.
      return [{ seq, kind: words(kind), change: from || to ? `${from ?? '—'} → ${to ?? '—'}` : null, attempt: num(e.attempt), at: when(e.at_ms) }];
    }),
    omitted: num(r.events_omitted) ?? 0,
  };
}

export interface TrainPlan {
  jobId: string;
  /** Why the run would be refused; null when it would start. */
  refused: string | null;
  existingState: string | null;
  dataset: string | null;
  model: string | null;
  method: string | null;
  warnings: string[];
}

/** The answer of `train` with `dryRun`. */
export function planOf(raw: unknown): TrainPlan | null {
  const r = obj(raw);
  const jobId = str(r.job_id);
  if (!jobId) return null;
  const request = obj(r.request);
  return {
    jobId,
    refused: str(r.refused),
    existingState: str(r.existing_state),
    dataset: str(obj(request.dataset).dataset_version),
    model: str(obj(request.base_model).id),
    method: str(request.method) ?? str(obj(r.support).method),
    warnings: strings(r.warnings),
  };
}

export const PLAN_ARGS: Readonly<Record<string, unknown>> = { action: 'train', dryRun: true };

/** Start the job the plan described: the same dataset and base model. */
export function startArgs(plan: TrainPlan): Record<string, unknown> {
  return {
    action: 'train',
    ...(plan.dataset ? { version: plan.dataset } : {}),
    ...(plan.model ? { model: plan.model } : {}),
  };
}

export function cancelArgs(jobId: string): Record<string, unknown> {
  return { action: 'train_cancel', job: jobId };
}

// ---- buttons ----

export interface ButtonState {
  /** The visible text and accessible name. */
  label: string;
  disabled: boolean;
  /** Why it is disabled; shown next to it. Null when enabled. */
  reason: string | null;
}

export const NEEDS_ADMIN = 'Needs the admin grant. The server refuses this without it.';

function button(label: string, reason: string | null): ButtonState {
  return { label, disabled: reason !== null, reason };
}

/** Any write of these pages: disabled without the admin grant. */
export function writeState(label: string, admin: boolean): ButtonState {
  return button(label, admin ? null : NEEDS_ADMIN);
}

/** Resolve one conflict: admin, an open conflict, and a resolution text. */
export function resolveState(conflict: ConflictRow, admin: boolean, resolution: string): ButtonState {
  if (!admin) return button('Resolve', NEEDS_ADMIN);
  if (conflict.state !== 'open') return button('Resolve', 'Only an open conflict can be resolved.');
  if (!resolution.trim()) return button('Resolve', 'Write how it was resolved first.');
  return button('Resolve', null);
}

/** Why the training gate is closed, in the server's words when it gave them. */
function gateClosed(gate: Gate): string | null {
  if (gate.enabled === true) return null;
  if (gate.reason) return gate.reason;
  return gate.enabled === false ? 'Training is off.' : 'The server did not say whether training is on.';
}

/** The dry-run plan: admin and an open training gate. */
export function planState(gate: Gate, admin: boolean): ButtonState {
  if (!admin) return button('Plan a job (dry run)', NEEDS_ADMIN);
  return button('Plan a job (dry run)', gateClosed(gate));
}

/**
 * Start (OD-35 answer 6): enabled only for an admin, while the training gate
 * is open, after a dry-run plan the server did not refuse. Otherwise disabled
 * with the reason.
 */
export function startState(gate: Gate, admin: boolean, plan: TrainPlan | null): ButtonState {
  if (!admin) return button('Start training', NEEDS_ADMIN);
  const closed = gateClosed(gate);
  if (closed) return button('Start training', closed);
  if (!plan) return button('Start training', 'Plan the job first (dry run).');
  if (plan.refused) return button('Start training', `The plan was refused: ${plan.refused}`);
  return button('Start training', null);
}

/** States a job can still be cancelled in. */
const CANCELLABLE = new Set(['queued', 'running']);

/** Cancel is offered for every queued or running job; null for any other. Disabled without admin. */
export function cancelState(job: JobRow, admin: boolean): ButtonState | null {
  if (!CANCELLABLE.has(job.state)) return null;
  return button(`Cancel job ${job.id}`, admin ? null : NEEDS_ADMIN);
}

// ---- evaluations ----

export interface Evaluations {
  /** The feasibility state as stored (`not_measured` under OD-26); null without a record. */
  state: string | null;
  reason: string | null;
  decidedBy: string | null;
  evaluatedAt: string | null;
  baseline: Fact[];
  learned: Fact[];
  /** Stored evaluation report ids. */
  ids: string[];
  note: string | null;
}

function systemFacts(raw: unknown): Fact[] {
  if (!isRecord(raw)) return [];
  return facts([
    ['System', str(raw.system)],
    ['Measured', yesNo(raw.measured)],
    ['Why not', str(raw.reason)],
    ['Evaluation', str(raw.eval_id)],
    ['Dataset', str(raw.dataset_version)],
    ['Items', count(raw.item_count)],
    ['MRR', num(raw.mrr) === null ? null : String(Number((raw.mrr as number).toFixed(4)))],
    ['Evidence coverage', num(raw.evidence_coverage) === null ? null : String(Number((raw.evidence_coverage as number).toFixed(4)))],
  ]);
}

/** The answer of `feasibility`: read only, with its state as stored. */
export function evaluationsOf(raw: unknown): Evaluations {
  const r = obj(raw);
  const record = isRecord(r.record) ? r.record : null;
  return {
    state: record ? str(record.state) : null,
    reason: record ? str(record.reason) : null,
    decidedBy: record ? str(record.decided_by) : null,
    evaluatedAt: record ? when(record.evaluated_at) : null,
    baseline: record ? systemFacts(record.baseline) : [],
    learned: record ? systemFacts(record.learned) : [],
    ids: strings(r.evaluations),
    note: str(r.note),
  };
}

/** The label of a feasibility state; `not_measured` reads "Not measured". */
export function feasibilityLabel(state: string | null): string {
  if (!state) return 'No record';
  const text = words(state);
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/** A badge tone for a state name; status is never told by colour alone (the label is the state). */
export function stateTone(state: string): 'ok' | 'warn' | 'danger' | 'info' | undefined {
  switch (state) {
    case 'on': case 'active': case 'succeeded': case 'built': case 'resolved': return 'ok';
    case 'off': case 'stale': case 'open': case 'conflicted': case 'cancelling': case 'cancelled': case 'not_measured': case 'deferred': return 'warn';
    case 'invalidated': case 'quarantined': case 'failed': case 'revoked': case 'unavailable': return 'danger';
    case 'queued': case 'running': return 'info';
    default: return undefined;
  }
}
