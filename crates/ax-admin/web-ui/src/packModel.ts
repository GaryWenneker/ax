// What the Policy pack section of Settings knows without React: how the
// answers of `ax_policy_pack` read, what is asked before a change, and how a
// package file becomes the text one call can carry.

export interface PackStatus {
  /** The pack folder, relative to the project. */
  packPath: string;
  hasManifest: boolean;
  rulesInPack: number;
  skillsInPack: number;
  exportedAt: number | null;
  sharedRules: number;
  sharedSkills: number;
  /** Imported items that differ from active ones wait for review. */
  requireReview: boolean;
}

export type Choice = 'overwrite' | 'skip';

export interface PreviewItem {
  kind: 'rule' | 'skill';
  id: string;
  /** `new` or `conflict`. */
  status: string;
  /** `new`, `identical` or how it differs. */
  compare: string;
  summary: string;
}

export interface Preview {
  name: string;
  items: PreviewItem[];
}

export interface Restore {
  written: string[];
  skipped: string[];
  errors: string[];
}

export interface Question {
  title: string;
  message: string;
  confirm: string;
}

/**
 * The largest package ax-admin sends: a call carries it as base64, and the
 * server accepts requests of 128 KiB.
 */
export const MAX_UPLOAD_BYTES = 88_000;

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string => (typeof v === 'string' ? v : '');
const count = (v: unknown): number => (typeof v === 'number' && Number.isInteger(v) && v >= 0 ? v : 0);
const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;
const strings = (v: unknown): string[] | null => (Array.isArray(v) ? v.filter((s): s is string => typeof s === 'string') : null);

export function parsePackStatus(raw: unknown): PackStatus | null {
  if (!isRecord(raw) || !text(raw.packPath)) return null;
  return {
    packPath: text(raw.packPath),
    hasManifest: raw.hasManifest === true,
    rulesInPack: count(raw.rulesInPack),
    skillsInPack: count(raw.skillsInPack),
    exportedAt: typeof raw.exportedAt === 'number' ? raw.exportedAt : null,
    sharedRules: count(raw.localSharedRules),
    sharedSkills: count(raw.localSharedSkills),
    requireReview: raw.requireReview === true,
  };
}

const both = (rules: number, skills: number) => `${plural(rules, 'rule', 'rules')}, ${plural(skills, 'skill', 'skills')}`;

/** Label and value per line of the status. */
export function statusFacts(status: PackStatus): [string, string][] {
  return [
    ['Pack folder', `${status.packPath} in the project`],
    ['In the pack', status.hasManifest ? both(status.rulesInPack, status.skillsInPack) : 'nothing exported yet'],
    ['Shared in the project', both(status.sharedRules, status.sharedSkills)],
    ['Imported items', status.requireReview ? 'wait for review when they differ from active ones' : 'become active at once'],
  ];
}

/** One sentence for an import answer; `null` when it is not one. */
export function importSummary(raw: unknown): string | null {
  if (!isRecord(raw)) return null;
  const added = count(raw.rulesAdded) + count(raw.skillsAdded);
  const updated = count(raw.rulesUpdated) + count(raw.skillsUpdated);
  const pending = count(raw.rulesPending) + count(raw.skillsPending);
  const skipped = count(raw.skipped);
  const parts = [
    added > 0 ? `${added} added` : '',
    updated > 0 ? `${updated} updated` : '',
    pending > 0 ? `${pending} waiting for review` : '',
    skipped > 0 ? `${skipped} unchanged` : '',
  ].filter(Boolean);
  return parts.length > 0 ? `${parts.join(', ')}.` : 'Nothing to import.';
}

export function importAsk(environment: string, force: boolean): Question {
  return {
    title: `Import the policy pack into ${environment}?`,
    message: force
      ? 'Rules and skills from the pack folder are added, and items that differ from active ones are overwritten without review.'
      : 'Rules and skills from the pack folder are added. Items that differ from active ones wait for review.',
    confirm: force ? 'Import and overwrite' : 'Import',
  };
}

/** Names typed one per line or separated by commas, once each, in order. */
export function namesFrom(typed: string): string[] {
  return [...new Set(typed.split(/[\n,]/).map((name) => name.trim()).filter(Boolean))];
}

export function createProblem(name: string, rules: readonly string[], skills: readonly string[]): string | null {
  if (!name.trim()) return 'Enter a name for the package.';
  if (rules.length === 0 && skills.length === 0) return 'Name at least one rule or skill.';
  return null;
}

export function toBase64(bytes: Uint8Array): string {
  let binary = '';
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary);
}

export function fromBase64(encoded: string): Uint8Array {
  const binary = atob(encoded);
  return Uint8Array.from(binary, (char) => char.charCodeAt(0));
}

/** A created package: a plain file name and its content. `null` when it is not one. */
export function parseCreated(raw: unknown): { filename: string; base64: string } | null {
  if (!isRecord(raw)) return null;
  const filename = text(raw.filename);
  const base64 = text(raw.zip_base64);
  return /^[A-Za-z0-9._-]+$/.test(filename) && base64 ? { filename, base64 } : null;
}

export function uploadProblem(bytes: number): string | null {
  if (bytes === 0) return 'This file is empty.';
  if (bytes > MAX_UPLOAD_BYTES) return `This package is ${Math.ceil(bytes / 1000)} kB: too large to send through ax-admin (${Math.floor(MAX_UPLOAD_BYTES / 1000)} kB at most). Restore it in the Command Center on the machine itself.`;
  return null;
}

export function parsePreview(raw: unknown): Preview | null {
  if (!isRecord(raw) || !Array.isArray(raw.items)) return null;
  const items = raw.items
    .filter(isRecord)
    .filter((item): item is Record<string, unknown> & { kind: 'rule' | 'skill' } => (item.kind === 'rule' || item.kind === 'skill') && text(item.id) !== '')
    .map((item) => ({ kind: item.kind, id: text(item.id), status: text(item.status), compare: text(item.compare), summary: text(item.summary) }));
  return { name: text(raw.name), items };
}

export const keyOf = (item: Pick<PreviewItem, 'kind' | 'id'>): string => `${item.kind}:${item.id}`;

/** New items come in; anything the project already has is left alone until the admin chooses. */
export function defaultChoice(item: PreviewItem): Choice {
  return item.status === 'new' ? 'overwrite' : 'skip';
}

/** One decision per item of the package: what was chosen, else skip. */
export function decisionsFor(items: readonly PreviewItem[], choices: Readonly<Record<string, Choice>>): Record<string, Choice> {
  return Object.fromEntries(items.map((item) => [keyOf(item), choices[keyOf(item)] ?? 'skip']));
}

/** The question before a restore; `null` when nothing would be written. */
export function restoreAsk(environment: string, items: readonly PreviewItem[], choices: Readonly<Record<string, Choice>>): Question | null {
  const chosen = items.filter((item) => choices[keyOf(item)] === 'overwrite');
  if (chosen.length === 0) return null;
  const fresh = chosen.filter((item) => item.status === 'new').length;
  const replaced = chosen.filter((item) => item.status !== 'new');
  const parts = [
    fresh > 0 ? `${fresh} ${fresh === 1 ? 'is' : 'are'} new.` : '',
    replaced.length > 0
      ? `${replaced.length} ${replaced.length === 1 ? 'replaces' : 'replace'} what the project has now: ${replaced.map((item) => item.id).join(', ')}.`
      : 'Nothing the project has is replaced.',
  ].filter(Boolean);
  return { title: `Restore ${plural(chosen.length, 'item', 'items')} into ${environment}?`, message: parts.join(' '), confirm: 'Restore' };
}

export function parseRestore(raw: unknown): Restore | null {
  if (!isRecord(raw)) return null;
  const written = strings(raw.written);
  if (!written) return null;
  return { written, skipped: strings(raw.skipped) ?? [], errors: strings(raw.errors) ?? [] };
}

export function restoreSummary(result: Restore): string {
  const head = result.written.length > 0
    ? `${result.written.length} restored${result.skipped.length > 0 ? `, ${result.skipped.length} left as they were` : ''}.`
    : 'Nothing restored.';
  return result.errors.length > 0 ? `${head} ${plural(result.errors.length, 'error', 'errors')}: ${result.errors.join('; ')}` : head;
}
