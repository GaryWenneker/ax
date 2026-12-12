// What the Global policy section of Settings knows without React: how the
// answers of `ax_global_policy` read, what a save sends and what a
// confirmation asks.

export type GlobalKind = 'rule' | 'skill';

export interface Capability {
  /** May create, change and delete global rules and skills. */
  manage: boolean;
  /** May appoint and revoke managers: an owner. */
  appoint: boolean;
  /** Why this credential may not change them; empty when it may. */
  reason: string;
}

export interface GlobalRow {
  kind: GlobalKind;
  id: string;
  /** A rule's level or a skill's description. */
  summary: string;
  /** Rules only: CRITICAL, WARNING or INFO as stored; empty for a skill. */
  level: string;
  /** What the item is for: a skill's description, or a rule's when it has one. */
  description: string;
  /** Given to agents on every turn. */
  alwaysApply: boolean;
  enabled: boolean;
  version: number;
  /** How many projects hold a global copy of this name. */
  copies: number;
  /** When it last changed, in ms since the epoch; 0 when not recorded. */
  changedMs: number;
  /** Why the stored row does not read as a rule or skill; empty when it does. */
  problem: string;
}

export interface GlobalItem {
  kind: GlobalKind;
  id: string;
  frontmatter: Record<string, unknown>;
  body: string;
  version: number;
  copies: number;
}

export interface Draft {
  kind: GlobalKind;
  /** The id of a rule or the name of a skill. */
  id: string;
  /** Rules only: CRITICAL, WARNING or INFO. */
  level: string;
  /** Skills only. */
  description: string;
  alwaysApply: boolean;
  /** One per line or separated by commas. */
  triggers: string;
  /** Rules only; one per line or separated by commas. */
  globs: string;
  body: string;
}

export interface Manager {
  memberId: string;
  name: string;
  role: string;
  /** False while the member is disabled or read-only: appointed, but without the capability. */
  active: boolean;
  grantedBy: string;
  grantedAt: string;
}

export interface Person {
  memberId: string;
  name: string;
  role: string;
}

export interface Managers {
  owners: Person[];
  managers: Manager[];
  /** Members an owner could appoint; empty for everybody else. */
  candidates: Person[];
}

export interface Question {
  title: string;
  message: string;
  confirm: string;
}

export const LEVELS = ['CRITICAL', 'WARNING', 'INFO'] as const;

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string => (typeof v === 'string' ? v : '');
const whole = (v: unknown, fallback: number): number => (typeof v === 'number' && Number.isInteger(v) && v >= 0 ? v : fallback);
const isKind = (v: unknown): v is GlobalKind => v === 'rule' || v === 'skill';

/** Reads what this credential may do. Anything unreadable means: read only. */
export function parseCapability(raw: unknown): Capability {
  const can = isRecord(raw) && isRecord(raw.can) ? raw.can : {};
  const manage = can.manage === true;
  return {
    manage,
    appoint: manage && can.appoint === true,
    reason: manage ? '' : (isRecord(raw) && text(raw.reason)) || 'Only an owner or a global policy manager that an owner appointed can change global rules and skills.',
  };
}

function parseRow(raw: unknown): GlobalRow | null {
  if (!isRecord(raw) || !isKind(raw.kind) || !text(raw.id)) return null;
  const fm = isRecord(raw.frontmatter) ? raw.frontmatter : {};
  return {
    kind: raw.kind,
    id: text(raw.id),
    summary: raw.kind === 'rule' ? text(fm.level) : text(fm.description),
    level: raw.kind === 'rule' ? text(fm.level) : '',
    description: text(fm.description),
    alwaysApply: fm.alwaysApply === true,
    enabled: fm.enabled !== false,
    version: whole(raw.version, 0),
    copies: whole(raw.copies, 1) || 1,
    changedMs: whole(raw.changedMs, 0),
    problem: text(raw.problem),
  };
}

/** Reads the list: rules first, then skills, each by id. `null` when it is not one. */
export function parseList(raw: unknown): GlobalRow[] | null {
  if (!isRecord(raw) || !Array.isArray(raw.items)) return null;
  return raw.items
    .map(parseRow)
    .filter((row): row is GlobalRow => row !== null)
    .sort((a, b) => a.kind.localeCompare(b.kind) || a.id.localeCompare(b.id));
}

/** Reads one item for editing. `null` without frontmatter and body. */
export function parseItem(raw: unknown): GlobalItem | null {
  if (!isRecord(raw) || !isKind(raw.kind) || !text(raw.id) || !isRecord(raw.item)) return null;
  const { frontmatter, body } = raw.item;
  if (!isRecord(frontmatter) || typeof body !== 'string') return null;
  return { kind: raw.kind, id: text(raw.id), frontmatter, body, version: whole(raw.version, 0), copies: whole(raw.copies, 1) || 1 };
}

const person = (raw: Record<string, unknown>): Person => ({ memberId: text(raw.memberId), name: text(raw.displayName) || text(raw.memberId), role: text(raw.role) });
const people = (raw: unknown): Record<string, unknown>[] => (Array.isArray(raw) ? raw.filter(isRecord).filter((row) => text(row.memberId)) : []);

/** Reads who manages global policy. `null` when the answer is not that list. */
export function parseManagers(raw: unknown): Managers | null {
  if (!isRecord(raw) || !Array.isArray(raw.managers)) return null;
  return {
    owners: people(raw.owners).map(person),
    managers: people(raw.managers).map((row) => ({ ...person(row), active: row.active !== false, grantedBy: text(row.grantedBy), grantedAt: text(row.grantedAt) })),
    candidates: people(raw.candidates).map(person),
  };
}

const lines = (list: unknown): string => (Array.isArray(list) ? list.filter((v): v is string => typeof v === 'string').join('\n') : '');
const split = (value: string): string[] => value.split(/[\n,]/).map((part) => part.trim()).filter(Boolean);

export function emptyDraft(kind: GlobalKind): Draft {
  return { kind, id: '', level: 'INFO', description: '', alwaysApply: false, triggers: '', globs: '', body: '' };
}

export function draftOf(item: GlobalItem): Draft {
  const fm = item.frontmatter;
  return {
    kind: item.kind,
    id: item.id,
    level: text(fm.level) || 'INFO',
    description: text(fm.description),
    alwaysApply: fm.alwaysApply === true,
    triggers: lines(fm.triggers),
    globs: lines(fm.globs),
    body: item.body,
  };
}

/** Why the draft cannot be sent, or `null`. `taken` holds the rows of the list; `editing` is the item being changed. */
export function draftProblem(draft: Draft, taken: readonly GlobalRow[], editing: GlobalItem | null): string | null {
  const id = draft.id.trim();
  const what = draft.kind === 'rule' ? 'id' : 'name';
  if (!id) return `Give the ${draft.kind} ${draft.kind === 'rule' ? 'an id' : 'a name'}.`;
  if (!/^[a-z0-9][a-z0-9._-]*$/.test(id)) return `The ${what} takes lowercase letters, digits, dots, hyphens and underscores, and starts with a letter or digit.`;
  if (!editing && taken.some((row) => row.kind === draft.kind && row.id === id)) return `A global ${draft.kind} named ${id} exists already. Edit that one.`;
  if (draft.kind === 'rule' && !LEVELS.includes(draft.level as typeof LEVELS[number])) return 'Choose a level: CRITICAL, WARNING or INFO.';
  if (draft.kind === 'skill' && !draft.description.trim()) return 'Describe when agents should use this skill.';
  if (!draft.body.trim()) return `Write the text of the ${draft.kind}.`;
  if (draft.kind === 'rule' && !draft.alwaysApply && split(draft.triggers).length === 0 && split(draft.globs).length === 0) return 'Give the rule a trigger or a file pattern, or turn on Always apply: otherwise no agent ever gets it.';
  return null;
}

/** Keys the server sets or refuses on a global item. */
const SERVER_KEYS = ['scope', 'source', 'rootId', 'root_id', 'storage'];

/**
 * The call that saves the draft. Editing keeps every frontmatter field the
 * form does not show and names the version that was read, so that a change
 * somebody else made in the meantime is refused instead of overwritten.
 */
export function saveArgs(draft: Draft, editing: GlobalItem | null): Record<string, unknown> {
  const frontmatter: Record<string, unknown> = { ...(editing?.frontmatter ?? {}) };
  for (const key of SERVER_KEYS) delete frontmatter[key];
  const id = editing ? editing.id : draft.id.trim();
  if (draft.kind === 'rule') {
    frontmatter.id = id;
    frontmatter.level = draft.level;
    frontmatter.globs = split(draft.globs);
  } else {
    frontmatter.name = id;
    frontmatter.description = draft.description.trim();
  }
  frontmatter.alwaysApply = draft.alwaysApply;
  frontmatter.triggers = split(draft.triggers);
  return { action: 'save', kind: draft.kind, item: { frontmatter, body: draft.body }, expected_version: editing ? editing.version : 0 };
}

export function deleteArgs(row: Pick<GlobalRow, 'kind' | 'id' | 'version'>): Record<string, unknown> {
  return { action: 'delete', kind: row.kind, id: row.id, expected_version: row.version };
}

export function listSummary(rows: readonly GlobalRow[]): string {
  const rules = rows.filter((row) => row.kind === 'rule').length;
  const skills = rows.length - rules;
  if (rows.length === 0) return 'No global rule or skill exists yet.';
  const count = (n: number, word: string) => `${n} ${word}${n === 1 ? '' : 's'}`;
  return `${count(rules, 'global rule')} and ${count(skills, 'global skill')}.`;
}

export function saveAsk(environment: string, draft: Draft, editing: GlobalItem | null): Question {
  const id = editing ? editing.id : draft.id.trim();
  return {
    title: editing ? `Save the global ${draft.kind} ${id}?` : `Create the global ${draft.kind} ${id}?`,
    message: `Global ${draft.kind}s apply to every project on the machine behind ${environment}, not only to this one. Agents there receive ${editing ? 'the new text' : 'it'} from now on.`,
    confirm: editing ? 'Save' : 'Create',
  };
}

export function deleteAsk(environment: string, row: Pick<GlobalRow, 'kind' | 'id' | 'copies'>): Question {
  const copies = row.copies > 1 ? ` All ${row.copies} global copies of this name are removed.` : '';
  return {
    title: `Delete the global ${row.kind} ${row.id}?`,
    message: `It stops applying to every project on the machine behind ${environment}.${copies} Its history is kept on the server; the ${row.kind} itself cannot be restored from here.`,
    confirm: 'Delete',
  };
}

export function grantAsk(environment: string, member: Person): Question {
  return {
    title: `Appoint ${member.name} as global policy manager?`,
    message: `${member.name} can then create, change and delete the rules and skills that apply to every project on the machine behind ${environment}. Only an owner can appoint or revoke a manager.`,
    confirm: 'Appoint',
  };
}

export function revokeAsk(environment: string, member: Person): Question {
  return {
    title: `Revoke ${member.name} as global policy manager?`,
    message: `${member.name} can still read the global rules and skills of ${environment} but no longer change them. This takes effect at once, also for tokens that are in use.`,
    confirm: 'Revoke',
  };
}

// ---------- The list and the blade ----------

/** Which kind the list shows. */
export type KindFilter = 'all' | GlobalKind;

export const KIND_FILTERS: readonly { id: KindFilter; label: string }[] = [
  { id: 'all', label: 'All' },
  { id: 'rule', label: 'Rules' },
  { id: 'skill', label: 'Skills' },
];

/** How many rows each filter tab holds. */
export function kindCounts(rows: readonly GlobalRow[]): Record<KindFilter, number> {
  const rule = rows.filter((row) => row.kind === 'rule').length;
  return { all: rows.length, rule, skill: rows.length - rule };
}

/**
 * The rows of one kind whose name, level or description holds every word of
 * `query`, case ignored. An empty query keeps every row of the kind.
 */
export function filterRows(rows: readonly GlobalRow[], kind: KindFilter, query: string): GlobalRow[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return rows.filter((row) => {
    if (kind !== 'all' && row.kind !== kind) return false;
    if (words.length === 0) return true;
    const hay = `${row.kind} ${row.id} ${row.level} ${row.description} ${row.problem}`.toLowerCase();
    return words.every((word) => hay.includes(word));
  });
}

/** What the list says when the filter leaves nothing. */
export function emptyFilterText(kind: KindFilter, query: string): string {
  const what = kind === 'rule' ? 'global rule' : kind === 'skill' ? 'global skill' : 'global rule or skill';
  return query.trim() ? `No ${what} matches \u201c${query.trim()}\u201d.` : `No ${what} exists yet.`;
}

/** The badge tone of a rule level: critical in red, a warning in amber, info in blue. */
export function levelTone(level: string): 'danger' | 'warn' | 'info' | undefined {
  switch (level.toUpperCase()) {
    case 'CRITICAL': return 'danger';
    case 'WARNING': return 'warn';
    case 'INFO': return 'info';
    default: return undefined;
  }
}

/** The version as the list shows it: v9, or "new" before the first save. */
export function versionLabel(version: number): string {
  return version > 0 ? `v${version}` : 'new';
}

/** True when the draft differs from what was opened (the stored item, or an empty one). */
export function draftChanged(draft: Draft, item: GlobalItem | null): boolean {
  const start = item ? draftOf(item) : emptyDraft(draft.kind);
  return (Object.keys(start) as (keyof Draft)[]).some((key) => start[key] !== draft[key]);
}

