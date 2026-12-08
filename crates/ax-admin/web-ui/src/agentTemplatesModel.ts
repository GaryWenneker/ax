// Templates and the version history of an agent in the admin (agent-orchestration-overhaul
// SPEC-08 U7, U2 and scenarios 6, 11): search, a free id to install under, what an
// install gives, and a restore based on the version the editor opened.

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

const text = (value: unknown): string => (typeof value === 'string' ? value : '');

export interface Template {
  id: string;
  name: string;
  description: string;
  tags: string[];
  /** The template as it is installed, for the read-only preview. */
  definition: Record<string, unknown>;
}

/** The templates of an `ax_orchestration templates` answer; null when it holds none. */
export function templatesFrom(answer: unknown): Template[] | null {
  if (!isObject(answer) || !Array.isArray(answer.templates)) return null;
  const list: Template[] = [];
  for (const entry of answer.templates) {
    if (!isObject(entry) || typeof entry.id !== 'string' || entry.id === '') return null;
    const metadata = isObject(entry.metadata) ? entry.metadata : {};
    list.push({
      id: entry.id,
      name: text(entry.name) || entry.id,
      description: text(entry.description),
      tags: Array.isArray(metadata.tags) ? metadata.tags.map(String) : [],
      definition: entry,
    });
  }
  return list;
}

/** Templates whose id, name, description or a tag holds the query, in any case. */
export function searchTemplates(list: readonly Template[], query: string): Template[] {
  const wanted = query.trim().toLowerCase();
  if (wanted === '') return [...list];
  return list.filter((template) => [template.id, template.name, template.description, ...template.tags].some((field) => field.toLowerCase().includes(wanted)));
}

const NAME_RULE = /^[a-z0-9][a-z0-9-]*$/;

/** `base` when it is free, otherwise `base-2`, `base-3`, … */
export function freeId(base: string, taken: readonly string[]): string {
  if (!taken.includes(base)) return base;
  for (let n = 2; ; n++) {
    const candidate = `${base}-${n}`;
    if (!taken.includes(candidate)) return candidate;
  }
}

/** Why an id cannot be used for a new agent; null when it can. The server checks again. */
export function idProblem(id: string, taken: readonly string[]): string | null {
  if (!NAME_RULE.test(id)) return 'A name of a-z, 0-9 and - is needed';
  if (taken.includes(id)) return `${id} is taken`;
  return null;
}

/** What an install gives (U7): the vendor is the machine's default runtime, when one is set. */
export function installNote(defaultRuntime: string | null): string {
  return defaultRuntime
    ? `Installed off, with no permissions. Its vendor is ${defaultRuntime}, the machine default.`
    : 'Installed off, with no permissions and no vendor: the machine sets no default runtime.';
}

export interface Revision {
  version: number;
  actor: string;
  createdAt: number | null;
  definition: unknown;
}

/** The revisions of an `agentHistory` answer, newest first; null when it holds none. */
export function revisionsFrom(answer: unknown): Revision[] | null {
  if (!isObject(answer) || !Array.isArray(answer.revisions)) return null;
  const list: Revision[] = [];
  for (const entry of answer.revisions) {
    if (!isObject(entry) || typeof entry.version !== 'number') return null;
    list.push({
      version: entry.version,
      actor: text(entry.actor) || 'unknown',
      createdAt: typeof entry.createdAt === 'number' ? entry.createdAt : null,
      definition: entry.definition,
    });
  }
  return list.sort((a, b) => b.version - a.version);
}

/** Restore `version` as a new revision, refused with `conflict` unless `basedOn` is still the stored one. */
export function restoreArgs(id: string, version: number, basedOn: number): Record<string, unknown> {
  return { action: 'agentRestore', id, version, basedOn };
}
