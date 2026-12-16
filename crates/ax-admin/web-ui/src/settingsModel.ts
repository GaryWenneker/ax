// What the Settings page knows without React: how an `ax_settings` answer is
// read, which rows a section shows, what changed, and what may be sent.

import { CHAT_KEYS, parseChatStyle, type ChatStyle } from './chatStyleModel.ts';

export type SettingValue = string | number | boolean | null;
export type SettingKind = 'boolean' | 'integer' | 'number' | 'string' | 'enum' | 'timezone' | 'envName' | 'text';
/** Where a value is kept: the machine decides, a project only restricts. */
export type SettingScope = 'machine' | 'project';
export type Values = Readonly<Record<string, SettingValue>>;

export interface SettingDef {
  key: string;
  group: string;
  label: string;
  description: string;
  type: SettingKind;
  default: SettingValue;
  options?: readonly { value: string; label: string }[];
  min?: number;
  max?: number;
  nullable?: boolean;
  /** The server shows this value and refuses a change of it. */
  readOnly?: boolean;
  /**
   * Why the server refuses a change of this row from here, in its own words
   * (a machine-wide switch remotely, OD-36). Only on a read-only row.
   */
  readOnlyReason?: string;
  /** The row is shown only while another setting has this value. */
  when?: { key: string; equals: SettingValue };
  /** What the number counts, shown next to it ("runs", "USD"). */
  unit?: string;
  /** The value a switched-off (null) number starts at when switched on. */
  initial?: number;
  /** `machine` when the value applies to every project on that machine. */
  scope?: SettingScope;
}

/** What the server reports about one optional module. */
export interface ModuleFacts {
  enabled: boolean;
  /** Why it is off; empty when on. */
  reason: string;
  maxConcurrency: number;
  /** Values the server ignored, each with the reason. */
  notes: string[];
  /** `false` when the server was built without the module (SPEC-12 V8). */
  builtIn?: false;
}

export interface SettingsData {
  settings: Record<string, SettingValue>;
  schema: SettingDef[];
  embeddings: { backend: string; model: string } | null;
  /** What a remote server says about itself; `null` from a local or older one. */
  remote: RemoteFacts | null;
  warnings: string[];
  /** The optional modules as the server enforces them; `null` from an older server. */
  modules: { orchestration: ModuleFacts | null; learnedMemory: LearnedMemoryFacts | null };
  /** Where a personal setting's value comes from (`.ax/settings.json`, `ax.json`, `default`), per key. */
  sources: Record<string, string>;
  /** Emoji in answers, edited in its own section; `null` from an older server. */
  chat: ChatStyle | null;
}

/**
 * `status.modules.learnedMemory` of `ax_settings`: learned memory and training
 * as their own gate code reads them on the server (P13 decision 1).
 */
export interface LearnedMemoryFacts {
  enabled: boolean;
  /** Why learned memory is off; empty when on. */
  reason: string;
  training: { enabled: boolean; reason: string };
  /** The memory provider layer, which also routes recall (OD-35 answer 2). */
  providers: { enabled: boolean; kinds: string[]; order: string[]; timeoutMs: number | null };
  warnings: string[];
}

export interface RemoteFacts {
  publicUrl: string;
  project: string;
  projectUrl: string;
  /** How people sign in, as a sentence part. */
  signIn: string;
  /** Replication can run on that server. */
  replication: boolean;
}

export interface SectionDef {
  id: string;
  label: string;
  icon: string;
  about: string;
}

/** Sections in display order. A group the page does not know lands in "Other". */
export const SECTIONS: readonly SectionDef[] = [
  { id: 'agent', label: 'Agent output', icon: 'hubot', about: 'What every agent connected to this environment receives from Ax.' },
  { id: 'reviews', label: 'Reviews', icon: 'comment-discussion', about: 'How agents write on pull requests.' },
  { id: 'ship', label: 'Ship', icon: 'rocket', about: 'The quality gate that runs before work is shipped.' },
  { id: 'provider', label: 'PR provider', icon: 'git-pull-request', about: 'Where ship opens and updates pull requests.' },
  { id: 'policy', label: 'Policy', icon: 'law', about: 'How rules and skills are kept and shared for this project.' },
  { id: 'learned', label: 'Learned memory', icon: 'library', about: 'Derived knowledge records and training on the server machine, advisory only. The machine decides: its switches are changed only with `ax settings set` on the server. Here a project can only switch them off for itself. Limits and the trainer are set in the machine config file only.' },
  { id: 'neural', label: 'Neural Intelligence', icon: 'sparkle', about: 'Learning from finished tasks: feedback, prediction, the statistical graph and semantic search. Each part is off until you switch it on, except semantic search, which waits for a measured model.' },
  { id: 'modules', label: 'Optional modules', icon: 'extensions', about: 'Parts of Ax that are off until you switch them on. A machine setting applies to every project on that machine; a project can only restrict it.' },
  // Sent by a full Ax only; a headless Ax keeps these two rows under Ship.
  { id: 'command-center', label: 'Dashboard (full Ax)', icon: 'dashboard', about: 'Settings of the dashboard that a full Ax runs on its machine. A headless Ax has none.' },
  { id: 'other', label: 'Other', icon: 'settings', about: 'Settings this version of the admin has no section for.' },
];

const KINDS: readonly string[] = ['boolean', 'integer', 'number', 'string', 'enum', 'timezone', 'envName', 'text'];

const isValue = (v: unknown): v is SettingValue =>
  v === null || typeof v === 'string' || typeof v === 'boolean' || (typeof v === 'number' && Number.isFinite(v));
const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string => (typeof v === 'string' ? v : '');

function parseDef(raw: unknown): SettingDef | null {
  if (!isRecord(raw)) return null;
  const key = text(raw.key);
  const type = text(raw.type);
  if (!key || !KINDS.includes(type) || !isValue(raw.default)) return null;
  const def: SettingDef = {
    key,
    group: text(raw.group) || 'other',
    label: text(raw.label) || key,
    description: text(raw.description),
    type: type as SettingKind,
    default: raw.default,
  };
  if (Array.isArray(raw.options)) {
    def.options = raw.options.filter(isRecord).map((o) => ({ value: text(o.value), label: text(o.label) || text(o.value) }));
  }
  if (typeof raw.min === 'number') def.min = raw.min;
  if (typeof raw.max === 'number') def.max = raw.max;
  if (raw.nullable === true) def.nullable = true;
  if (raw.readOnly === true) def.readOnly = true;
  if (def.readOnly && text(raw.readOnlyReason).trim()) def.readOnlyReason = text(raw.readOnlyReason).trim();
  if (isRecord(raw.when) && text(raw.when.key) && isValue(raw.when.equals)) {
    def.when = { key: text(raw.when.key), equals: raw.when.equals };
  }
  if (text(raw.unit)) def.unit = text(raw.unit);
  if (typeof raw.initial === 'number' && Number.isFinite(raw.initial)) def.initial = raw.initial;
  if (raw.scope === 'machine' || raw.scope === 'project') def.scope = raw.scope;
  return def;
}

/** One module's state from `status.modules`, or from the `module` action of `ax_orchestration`. */
export function parseModule(raw: unknown): ModuleFacts | null {
  if (!isRecord(raw) || typeof raw.enabled !== 'boolean') return null;
  const facts: ModuleFacts = {
    enabled: raw.enabled,
    reason: text(raw.reason),
    maxConcurrency: typeof raw.maxConcurrency === 'number' ? raw.maxConcurrency : 1,
    notes: Array.isArray(raw.notes) ? raw.notes.filter((n): n is string => typeof n === 'string') : [],
  };
  if (raw.builtIn === false) facts.builtIn = false;
  return facts;
}

function parseRemote(raw: unknown): RemoteFacts | null {
  if (!isRecord(raw)) return null;
  const publicUrl = text(raw.public_url);
  const project = text(raw.project);
  const projectUrl = text(raw.project_url);
  if (!publicUrl || !project || !projectUrl) return null;
  const signIn = isRecord(raw.sign_in) ? raw.sign_in : {};
  return {
    publicUrl,
    project,
    projectUrl,
    signIn: signIn.built_in === true ? 'Built-in sign-in of this server' : text(signIn.provider) || 'An external sign-in provider',
    replication: raw.replication === true,
  };
}

/** Reads the structured answer of `ax_settings`. `null` when it is not one. */
export function parseSettings(raw: unknown): SettingsData | null {
  if (!isRecord(raw) || !isRecord(raw.settings) || !Array.isArray(raw.schema)) return null;
  // The chat settings have their own section (Chat style), not generic rows.
  const schema = raw.schema.map(parseDef).filter((def): def is SettingDef => def !== null && !CHAT_KEYS.includes(def.key));
  const settings: Record<string, SettingValue> = {};
  for (const def of schema) {
    const value = raw.settings[def.key];
    settings[def.key] = isValue(value) ? value : def.default;
  }
  const embed = isRecord(raw.status) && isRecord(raw.status.embeddings) ? raw.status.embeddings : null;
  return {
    settings,
    schema,
    embeddings: embed ? { backend: text(embed.backend), model: text(embed.model) } : null,
    remote: isRecord(raw.status) ? parseRemote(raw.status.remote) : null,
    warnings: Array.isArray(raw.warnings) ? raw.warnings.filter((w): w is string => typeof w === 'string') : [],
    modules: {
      orchestration: isRecord(raw.status) && isRecord(raw.status.modules) ? parseModule(raw.status.modules.orchestration) : null,
      learnedMemory: isRecord(raw.status) && isRecord(raw.status.modules) ? parseLearnedMemory(raw.status.modules.learnedMemory) : null,
    },
    sources: isRecord(raw.sources)
      ? Object.fromEntries(Object.entries(raw.sources).filter((e): e is [string, string] => typeof e[1] === 'string' && e[1] !== ''))
      : {},
    chat: parseChatStyle(raw),
  };
}

/** Prefixes of the keys whose change switches a module, and so its pages, on or off. */
const MODULE_PREFIXES: readonly string[] = ['orchestration.', 'memoryProviders.', 'learnedMemory.'];

/**
 * True when a save changed a setting of an optional module (orchestration,
 * the memory provider layer, learned memory or training): the navigation must
 * look again.
 */
export function touchesModules(changed: readonly string[]): boolean {
  return changed.some((key) => MODULE_PREFIXES.some((prefix) => key.startsWith(prefix)));
}

const strings = (v: unknown): string[] => (Array.isArray(v) ? v.filter((s): s is string => typeof s === 'string') : []);

/** `status.modules.learnedMemory`, or `null` when it is not one (an older server sends none). */
export function parseLearnedMemory(raw: unknown): LearnedMemoryFacts | null {
  if (!isRecord(raw) || typeof raw.enabled !== 'boolean') return null;
  const training: Record<string, unknown> = isRecord(raw.training) ? raw.training : {};
  const providers: Record<string, unknown> = isRecord(raw.providers) ? raw.providers : {};
  return {
    enabled: raw.enabled,
    reason: raw.enabled ? '' : text(raw.reason),
    training: {
      // Training never runs while learned memory is off, whatever the answer says.
      enabled: raw.enabled && training.enabled === true,
      reason: training.enabled === true && raw.enabled ? '' : text(training.reason),
    },
    providers: {
      enabled: providers.enabled === true,
      kinds: strings(providers.kinds),
      order: strings(providers.order),
      timeoutMs: typeof providers.timeoutMs === 'number' && Number.isFinite(providers.timeoutMs) ? providers.timeoutMs : null,
    },
    warnings: strings(raw.warnings),
  };
}

/** The banner above the Learned memory rows: what the server enforces, in words. */
export interface LearnedBanner {
  tone: 'ok' | 'info';
  title: string;
  lines: string[];
}

/**
 * How the machine-wide switches are turned on (OD-36): only on the server
 * itself. From here a project can only switch learned memory and training off.
 */
export const SWITCH_ON_HINT = 'Learned memory and training are switched on for the whole machine on the server only: `ax settings set memoryProviders.enabled=true memoryProviders.providers.learned=true`, and `learnedMemory.training.enabled=true` for training. From here this project can only switch them off for itself.';

/** The banner for `status.modules.learnedMemory`; `null` when the server does not report it. */
export function learnedBanner(facts: LearnedMemoryFacts | null): LearnedBanner | null {
  if (!facts) return null;
  const lines: string[] = [];
  lines.push(facts.enabled
    ? 'Its pages are in the navigation. Records are derived and advisory: they never count as verified evidence.'
    : `Off: ${facts.reason || 'it is switched off'}. Its pages, except the overview, are hidden. Stored records are kept.`);
  lines.push(facts.training.enabled
    ? 'Training is on: jobs may run on the server machine within the limits below.'
    : `Training is off: ${facts.training.reason || 'it is switched off'}.`);
  if (facts.providers.enabled) {
    const order = facts.providers.order.length > 0 ? facts.providers.order : facts.providers.kinds;
    const kinds = order.length > 0 ? ` (${order.join(', ')})` : '';
    lines.push(`The memory provider layer is on, so recall is routed through the providers${kinds}, not only learned memory.`);
  } else {
    lines.push('The memory provider layer is off: recall is not routed through providers, and learned memory cannot be on.');
  }
  if (!facts.enabled || !facts.training.enabled) lines.push(SWITCH_ON_HINT);
  for (const warning of facts.warnings) lines.push(`Warning: ${warning}`);
  return {
    tone: facts.enabled ? 'ok' : 'info',
    title: `Learned memory is ${facts.enabled ? 'on' : 'off'}`,
    lines,
  };
}

/** The switch that turns on the memory provider layer, and with it recall routing (P12.E). */
export const PROVIDER_LAYER = 'memoryProviders.enabled';
const EXTERNAL_TRAINING = 'learnedMemory.training.allowExternalTraining';
/** The machine-file rows that name a process the server would run. */
const TRAINER_PROCESS: readonly string[] = ['learnedMemory.training.trainer.command', 'learnedMemory.training.trainer.workingDir'];

/** False for a row the server shows but refuses to change. */
export function isEditable(def: SettingDef): boolean {
  return def.readOnly !== true;
}

/**
 * Why a read-only row cannot be changed here, as a sentence for the row.
 * `null` for a row that can be changed.
 */
export function readOnlyReason(def: SettingDef): string | null {
  if (isEditable(def)) return null;
  // The server's own reason first (a machine-wide switch remotely, OD-36).
  if (def.readOnlyReason) return sentence(def.readOnlyReason);
  if (def.key === EXTERNAL_TRAINING) return 'Not permitted in this release: training runs on the server machine only, whatever its config file says.';
  if (TRAINER_PROCESS.includes(def.key)) {
    return 'Set only in ~/.ax/config.json on the server machine. It is never changed from here: a trainer command or folder written remotely would run programs on that machine.';
  }
  if (def.group === 'learned') {
    return 'Set only in ~/.ax/config.json on the server machine. A project may lower a limit in its ax.json.';
  }
  return 'The server reports this value and does not let it be changed here.';
}

/** `text` as a sentence: a capital first letter and a closing full stop. */
function sentence(value: string): string {
  const trimmed = value.trim();
  const capital = trimmed.charAt(0).toUpperCase() + trimmed.slice(1);
  return /[.!?]$/.test(capital) ? capital : `${capital}.`;
}

/**
 * Extra sentences a row needs beyond the server's description: the reason a
 * read-only row is disabled, and for the provider layer that it also routes
 * recall (OD-35 answer 2), whatever an older server's description says.
 */
export function rowNotes(def: SettingDef): string[] {
  const notes: string[] = [];
  const locked = readOnlyReason(def);
  if (locked) notes.push(locked);
  if (def.key === PROVIDER_LAYER) {
    notes.push('Switching it on also turns on recall routing through the memory providers for every project on this machine, not only learned memory.');
  }
  return notes;
}

/** How a read-only value is shown: on/off, a number with its unit, or the text. */
export function readOnlyText(def: SettingDef, value: SettingValue): string {
  if (typeof value === 'boolean') return value ? 'On' : 'Off';
  if (typeof value === 'number') return def.unit ? `${value} ${def.unit}` : String(value);
  return value ?? '';
}

/** The sections that have at least one setting, each with its rows in schema order. */
export function sectionsOf(schema: readonly SettingDef[]): { section: SectionDef; defs: SettingDef[] }[] {
  const known = new Set(SECTIONS.map((s) => s.id));
  const home = (def: SettingDef) => (known.has(def.group) ? def.group : 'other');
  return SECTIONS
    .map((section) => ({ section, defs: schema.filter((def) => home(def) === section.id) }))
    .filter((entry) => entry.defs.length > 0);
}

/** False while the setting this one depends on has another value. */
export function isVisible(def: SettingDef, draft: Values): boolean {
  return !def.when || draft[def.when.key] === def.when.equals;
}

/** Case-insensitive match on label, description and key; every word must be found. */
export function matches(def: SettingDef, query: string): boolean {
  const haystack = `${def.label} ${def.description} ${def.key}`.toLowerCase();
  return query.toLowerCase().split(/\s+/).filter(Boolean).every((word) => haystack.includes(word));
}

/** Keys whose draft differs from the server, in schema order. */
export function changedKeys(schema: readonly SettingDef[], server: Values, draft: Values): string[] {
  return schema.filter((def) => !def.readOnly).map((def) => def.key).filter((key) => draft[key] !== server[key]);
}

/** The `values` of one `set`: only what changed. */
export function payload(schema: readonly SettingDef[], server: Values, draft: Values): Record<string, SettingValue> {
  return Object.fromEntries(changedKeys(schema, server, draft).map((key) => [key, draft[key] ?? null]));
}

/**
 * Why `value` cannot be sent, or `null` when it can. The server checks again
 * and is the authority; this only saves a round trip for the obvious cases.
 */
export function check(def: SettingDef, value: SettingValue): string | null {
  switch (def.type) {
    case 'boolean':
      return typeof value === 'boolean' ? null : 'Choose on or off.';
    case 'integer': {
      if (value === null) return def.nullable ? null : 'Enter a number.';
      if (typeof value !== 'number' || !Number.isInteger(value)) return 'Enter a whole number.';
      const { min = -Infinity, max = Infinity } = def;
      return value < min || value > max ? `Enter a number from ${min} to ${max}.` : null;
    }
    case 'number': {
      if (value === null) return def.nullable ? null : 'Enter a number.';
      if (typeof value !== 'number' || !Number.isFinite(value)) return 'Enter a number.';
      const { min = -Infinity, max = Infinity } = def;
      return value < min || value > max ? `Enter a number from ${min} to ${max}.` : null;
    }
    case 'enum':
      return def.options?.some((o) => o.value === value) ? null : 'Choose one of the listed values.';
    case 'envName':
      return typeof value === 'string' && /^[A-Za-z_][A-Za-z0-9_]{0,63}$/.test(value.trim())
        ? null
        : 'Enter the name of the variable (letters, digits and _), not the token itself.';
    case 'timezone':
      return typeof value === 'string' && (value.trim() === '' || value.trim() === 'UTC' || /^[A-Za-z]+(\/[A-Za-z0-9_+-]+){1,2}$/.test(value.trim()))
        ? null
        : 'Enter a zone such as Europe/Amsterdam, or leave it empty for local time.';
    case 'text':
      return typeof value === 'string' ? null : 'Enter text.';
    case 'string':
      if (typeof value !== 'string') return 'Enter text.';
      return value.trim().length > 200 ? 'Use at most 200 characters.' : null;
  }
}

/** Draft problems of the changed, visible rows: key to message. */
export function problems(schema: readonly SettingDef[], server: Values, draft: Values): Record<string, string> {
  const changed = new Set(changedKeys(schema, server, draft));
  const found: Record<string, string> = {};
  for (const def of schema) {
    if (!changed.has(def.key) || !isVisible(def, draft)) continue;
    const problem = check(def, draft[def.key] ?? null);
    if (problem) found[def.key] = problem;
  }
  return found;
}

/** The setting a server error is about: its message names the key, then says what is wrong. */
export function errorKey(message: string, schema: readonly SettingDef[]): string | null {
  const hits = schema.map((def) => def.key).filter((key) => ` ${message}`.includes(` ${key} `));
  return hits.sort((a, b) => b.length - a.length)[0] ?? null;
}

/** What is wrong with `key`, as a sentence for its row. */
export function errorDetail(message: string, key: string): string {
  const at = ` ${message}`.indexOf(` ${key} `);
  if (at < 0) return message;
  const rest = message.slice(at + key.length + 1);
  return rest.charAt(0).toUpperCase() + rest.slice(1);
}

/** "1 unsaved change" / "3 unsaved changes". */
export function unsavedLabel(count: number): string {
  return `${count} unsaved change${count === 1 ? '' : 's'}`;
}

const RULES_FOLDER = 'policy.agentsDir';

/**
 * The question before a save that renames the rules folder: the server moves
 * that folder. `null` when the save does not rename it.
 */
export function renameAsk(environment: string, server: Values, draft: Values): { title: string; message: string; confirm: string } | null {
  const from = server[RULES_FOLDER];
  const next = draft[RULES_FOLDER];
  if (typeof from !== 'string' || typeof next !== 'string') return null;
  const to = next.trim() || '.agents';
  if (to === from) return null;
  return {
    title: `Move the rules folder of ${environment}?`,
    message: `The folder ${from} on the server machine is renamed to ${to}, with every rule and skill in it.`,
    confirm: 'Save and move',
  };
}

const ORCHESTRATION = 'orchestration.enabled';
const PROJECT_ORCHESTRATION = 'orchestration.project.enabled';

/**
 * The question before a save that switches Agent orchestration off on the
 * machine: running runs are stopped. `null` when the save does not do that.
 */
export function moduleOffAsk(environment: string, server: Values, draft: Values): { title: string; message: string; confirm: string } | null {
  const kept = 'Agents, schedules, runs and logs are kept, and switching it on again does not start old queued runs.';
  if (server[ORCHESTRATION] === true && draft[ORCHESTRATION] === false) {
    return {
      title: `Switch Agent orchestration off on ${environment}?`,
      message: `No agent run, schedule, event or workflow starts any more, on every project of that machine. Runs that are running are stopped and runs that wait are cancelled. ${kept}`,
      confirm: 'Switch off',
    };
  }
  // The project switching itself off stops this project's runs.
  if (server[PROJECT_ORCHESTRATION] === true && draft[PROJECT_ORCHESTRATION] === false && draft[ORCHESTRATION] !== false) {
    return {
      title: `Switch Agent orchestration off for this project on ${environment}?`,
      message: `No agent run, schedule, event or workflow of this project starts any more. Its running runs are stopped and its waiting runs are cancelled. ${kept}`,
      confirm: 'Switch off for this project',
    };
  }
  return null;
}
