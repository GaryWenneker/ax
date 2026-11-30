// What the Knowledge export section of Settings knows without React: how the
// answers of `ax_knowledge_export` read and what may be done next.

export interface KnowledgeStatus {
  /** False when the project switched the export off in ax.json. */
  enabled: boolean;
  /** The export folder as configured, relative to the project. */
  outDir: string;
  /** False when that folder is not inside the project. */
  usable: boolean;
  problem: string | null;
  /** A bundle is there. */
  bundle: boolean;
  /** When the bundle was written, in milliseconds since 1970; `null` when unknown. */
  written: number | null;
  /** The project switched wiki publishing on and named a remote. */
  canPublish: boolean;
}

export interface PublishResult {
  /** The folder inside the wiki. */
  subdir: string;
  filesCopied: number;
  committed: boolean;
  pushed: boolean;
  /** A preview: nothing was changed. */
  dryRun: boolean;
}

export interface ExportResult {
  exported: number;
  /** Kind and count, largest first. */
  byKind: [string, number][];
  outDir: string;
}

export interface Validation {
  ok: boolean;
  missingIndex: boolean;
  pages: number;
  /** The links the server listed; `danglingLinkCount` may be higher. */
  danglingLinks: string[];
  danglingLinkCount: number;
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string => (typeof v === 'string' ? v : '');
const count = (v: unknown): number | null => (typeof v === 'number' && Number.isInteger(v) && v >= 0 ? v : null);
const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** Reads a `status` answer. `null` when it is not one. */
export function parseKnowledge(raw: unknown): KnowledgeStatus | null {
  if (!isRecord(raw) || !text(raw.outDir) || !('enabled' in raw)) return null;
  return {
    enabled: raw.enabled === true,
    outDir: text(raw.outDir),
    usable: raw.usable === true,
    problem: text(raw.problem) || null,
    bundle: raw.bundle === true,
    written: typeof raw.written === 'number' && Number.isFinite(raw.written) ? raw.written : null,
    canPublish: isRecord(raw.wiki) && raw.wiki.enabled === true && raw.wiki.remote === true,
  };
}

/** Reads an `export` answer. `null` when it is not one. */
export function parseExport(raw: unknown): ExportResult | null {
  if (!isRecord(raw)) return null;
  const exported = count(raw.exported);
  if (exported === null || !text(raw.outDir)) return null;
  const byKind = isRecord(raw.byKind)
    ? Object.entries(raw.byKind).filter((entry): entry is [string, number] => count(entry[1]) !== null).sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
    : [];
  return { exported, byKind, outDir: text(raw.outDir) };
}

/** Reads a `validate` answer. `null` when it is not one. */
export function parseValidation(raw: unknown): Validation | null {
  if (!isRecord(raw) || typeof raw.ok !== 'boolean') return null;
  const pages = count(raw.pages);
  if (pages === null) return null;
  const danglingLinks = Array.isArray(raw.danglingLinks) ? raw.danglingLinks.filter((l): l is string => typeof l === 'string') : [];
  return {
    ok: raw.ok,
    missingIndex: raw.missingIndex === true,
    pages,
    danglingLinks,
    danglingLinkCount: Math.max(count(raw.danglingLinkCount) ?? 0, danglingLinks.length),
  };
}

function ago(written: number, now: number): string {
  const minutes = Math.floor(Math.max(0, now - written) / 60_000);
  if (minutes < 1) return 'just now';
  if (minutes < 60) return `${plural(minutes, 'minute', 'minutes')} ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${plural(hours, 'hour', 'hours')} ago`;
  return `${plural(Math.floor(hours / 24), 'day', 'days')} ago`;
}

/** The badge of the section and which buttons are open. */
export function statusLine(status: KnowledgeStatus, now: number): { tone: 'ok' | 'idle' | 'warn' | 'error'; label: string; canExport: boolean; canValidate: boolean } {
  if (!status.usable) return { tone: 'error', label: 'the export folder is not usable', canExport: false, canValidate: false };
  if (!status.enabled) return { tone: 'warn', label: 'switched off in ax.json', canExport: false, canValidate: status.bundle };
  if (!status.bundle) return { tone: 'idle', label: 'no bundle yet', canExport: true, canValidate: false };
  return { tone: 'ok', label: status.written === null ? 'a bundle is there' : `bundle written ${ago(status.written, now)}`, canExport: true, canValidate: true };
}

export function exportSummary(result: ExportResult): string {
  return `Exported ${plural(result.exported, 'page', 'pages')} to ${result.outDir}.`;
}

export function validationSummary(result: Validation): string {
  const pages = plural(result.pages, 'page', 'pages');
  if (result.ok) return `${pages}, no problems.`;
  const parts = [`${pages}.`];
  if (result.missingIndex) parts.push('The index page is missing.');
  const total = result.danglingLinkCount;
  if (total > 0) {
    const listed = result.danglingLinks.length;
    parts.push(`${plural(total, 'link leads', 'links lead')} nowhere${listed < total ? `; the first ${listed} are listed` : ''}.`);
  }
  return parts.join(' ');
}

/** The question before an export: it names the environment and the folder. */
export function exportAsk(environment: string, outDir: string, bundle: boolean): { title: string; message: string; confirm: string } {
  return {
    title: `Export the knowledge of ${environment}?`,
    message: bundle ? `The bundle in ${outDir} on that machine is replaced.` : `A bundle is written to ${outDir} on that machine.`,
    confirm: 'Export',
  };
}

/** Reads a `publish` answer. `null` when it is not one. */
export function parsePublish(raw: unknown): PublishResult | null {
  if (!isRecord(raw)) return null;
  const filesCopied = count(raw.filesCopied);
  if (filesCopied === null) return null;
  return { subdir: text(raw.subdir), filesCopied, committed: raw.committed === true, pushed: raw.pushed === true, dryRun: raw.dryRun === true };
}

export function publishSummary(result: PublishResult): string {
  const pages = plural(result.filesCopied, 'page', 'pages');
  const where = result.subdir ? `, under ${result.subdir}` : '';
  if (result.dryRun) return `A publish would copy ${pages} to the wiki${where}. Nothing was changed.`;
  if (result.pushed) return `Published ${pages} to the wiki${where}.`;
  if (result.committed) return `Committed ${pages} in the server's wiki clone. They were not pushed.`;
  return 'The wiki already holds this bundle. Nothing was published.';
}

/** The question before a publish: it says whose credentials push. */
export function publishAsk(environment: string): { title: string; message: string; confirm: string } {
  return {
    title: `Publish the knowledge of ${environment} to its wiki?`,
    message: 'The server copies the bundle into the wiki remote of the project, commits and pushes, with the git credentials of the server machine.',
    confirm: 'Publish',
  };
}

