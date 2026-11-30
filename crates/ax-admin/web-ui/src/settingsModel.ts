// What the Settings page knows without React: how an `ax_settings` answer is
// read, which rows a section shows, what changed, and what may be sent.

export type SettingValue = string | number | boolean | null;
export type SettingKind = 'boolean' | 'integer' | 'string' | 'enum' | 'timezone' | 'envName' | 'text';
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
  /** The row is shown only while another setting has this value. */
  when?: { key: string; equals: SettingValue };
}

export interface SettingsData {
  settings: Record<string, SettingValue>;
  schema: SettingDef[];
  embeddings: { backend: string; model: string } | null;
  /** What a remote server says about itself; `null` from a local or older one. */
  remote: RemoteFacts | null;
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
  // Sent by a full Ax only; a headless Ax keeps these two rows under Ship.
  { id: 'command-center', label: 'Dashboard (full Ax)', icon: 'dashboard', about: 'Settings of the dashboard that a full Ax runs on its machine. A headless Ax has none.' },
  { id: 'other', label: 'Other', icon: 'settings', about: 'Settings this version of the admin has no section for.' },
];

const KINDS: readonly string[] = ['boolean', 'integer', 'string', 'enum', 'timezone', 'envName', 'text'];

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
  if (isRecord(raw.when) && text(raw.when.key) && isValue(raw.when.equals)) {
    def.when = { key: text(raw.when.key), equals: raw.when.equals };
  }
  return def;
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
  const schema = raw.schema.map(parseDef).filter((def): def is SettingDef => def !== null);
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
  };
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

