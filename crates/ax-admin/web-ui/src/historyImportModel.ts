/** The claude.ai export import on the History page: what the server answers, read safely. */

/** Largest export sent through ax-admin; a bigger one is imported with `ax history import` on the machine. */
export const MAX_EXPORT_BYTES = 100 * 1000 * 1000;

export interface ImportCounts { conversations: number; turns: number; newTurns: number }
export interface ImportReport {
  dryRun: boolean;
  conversations: number;
  skipped: number;
  projects: { project: string; counts: ImportCounts }[];
  unassigned: ImportCounts;
}
export interface Unassigned { uuid: string; title: string; createdAtMs: number; turns: number }

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const count = (v: unknown): number => (typeof v === 'number' && Number.isFinite(v) && v >= 0 ? Math.floor(v) : 0);

function counts(raw: unknown): ImportCounts {
  const r = isRecord(raw) ? raw : {};
  return { conversations: count(r.conversations), turns: count(r.turns), newTurns: count(r.newTurns) };
}

/** The import report, or `null` when the answer is not one. */
export function parseImportReport(raw: unknown): ImportReport | null {
  if (!isRecord(raw) || typeof raw.conversations !== 'number') return null;
  const projects = isRecord(raw.projects)
    ? Object.entries(raw.projects).map(([project, c]) => ({ project, counts: counts(c) })).sort((a, b) => a.project.localeCompare(b.project))
    : [];
  return { dryRun: raw.dryRun === true, conversations: count(raw.conversations), skipped: count(raw.skipped), projects, unassigned: counts(raw.unassigned) };
}

/** The conversations waiting for a project. */
export function parseUnassigned(raw: unknown): Unassigned[] {
  if (!isRecord(raw) || !Array.isArray(raw.conversations)) return [];
  return raw.conversations.filter(isRecord).flatMap((c) => {
    if (typeof c.uuid !== 'string' || !c.uuid) return [];
    return [{ uuid: c.uuid, title: typeof c.title === 'string' && c.title ? c.title : 'Untitled chat', createdAtMs: count(c.createdAtMs), turns: count(c.turns) }];
  });
}

/** Why a chosen file cannot be sent, or `null`. */
export function exportProblem(name: string, bytes: number): string | null {
  if (bytes === 0) return 'This file is empty.';
  if (!/\.(zip|json)$/i.test(name)) return 'Choose the export zip from claude.ai, or the conversations.json inside it.';
  if (bytes > MAX_EXPORT_BYTES) return `This export is ${Math.ceil(bytes / 1e6)} MB: too large to send through ax-admin (${MAX_EXPORT_BYTES / 1e6} MB at most). Run \`ax history import <file>\` on the machine itself.`;
  return null;
}

/** One line per project for the preview and the result. */
export function reportLines(report: ImportReport): string[] {
  const verb = report.dryRun ? 'would get' : 'got';
  const lines = report.projects.map(({ project, counts: c }) =>
    `${project} ${verb} ${c.newTurns} new ${c.newTurns === 1 ? 'turn' : 'turns'} from ${c.conversations} ${c.conversations === 1 ? 'conversation' : 'conversations'}`);
  if (report.unassigned.conversations > 0) {
    lines.push(`Unassigned: ${report.unassigned.conversations} ${report.unassigned.conversations === 1 ? 'conversation' : 'conversations'} about ax that name no project`);
  }
  lines.push(`Left out: ${report.skipped} of ${report.conversations} conversations are about no project`);
  return lines;
}

// ---------------------------------------------------------------------------
// Agent chats on this machine (ax_history action=sources|import|import_status)
// ---------------------------------------------------------------------------

/** One agent's chats on the machine, as `action=sources` counts them. */
export interface VendorSource {
  vendor: string;
  label: string;
  detected: boolean;
  path: string;
  sessionsFound: number;
  newSessions: number;
  updatedSessions: number;
  newTurns: number;
  alreadyIndexed: number;
  unassignedSessions: number;
  lastImportMs: number | null;
  errors: string[];
}

export interface SourcesReport { dryRun: boolean; complete: boolean; vendors: VendorSource[]; newTurns: number; alreadyIndexed: number }

/** One chat a run imports, or would: a row of the preview list. */
export interface PreviewRow { vendor: string; sessionId: string; title: string; project: string | null; newTurns: number; firstMs: number; lastMs: number }

export interface ImportJob {
  jobId: string;
  status: 'running' | 'done' | 'failed';
  progress: { vendor: string; sessionsTotal: number; sessionsDone: number; newTurns: number };
  report: SourcesReport | null;
  error: string | null;
}

const text = (v: unknown, empty = ''): string => (typeof v === 'string' ? v : empty);

/** The per-agent counts, or `null` when the answer is not one. */
export function parseSources(raw: unknown): SourcesReport | null {
  if (!isRecord(raw) || !Array.isArray(raw.vendors)) return null;
  const vendors = raw.vendors.filter(isRecord).flatMap((v) => {
    const vendor = text(v.vendor);
    if (!vendor) return [];
    return [{
      vendor,
      label: text(v.label, vendor),
      detected: v.detected === true,
      path: text(v.path),
      sessionsFound: count(v.sessionsFound),
      newSessions: count(v.newSessions),
      updatedSessions: count(v.updatedSessions),
      newTurns: count(v.newTurns),
      alreadyIndexed: count(v.alreadyIndexed),
      unassignedSessions: count(v.unassignedSessions),
      lastImportMs: typeof v.lastImportMs === 'number' && v.lastImportMs > 0 ? v.lastImportMs : null,
      errors: Array.isArray(v.errors) ? v.errors.filter((e): e is string => typeof e === 'string') : [],
    }];
  });
  return { dryRun: raw.dryRun === true, complete: raw.complete !== false, vendors, newTurns: count(raw.newTurns), alreadyIndexed: count(raw.alreadyIndexed) };
}

/** A job's state from `action=import` or `action=import_status`. */
export function parseJob(raw: unknown): ImportJob | null {
  if (!isRecord(raw)) return null;
  const jobId = text(raw.jobId);
  if (!jobId) return null;
  const status = raw.status === 'done' || raw.status === 'failed' ? raw.status : 'running';
  const p = isRecord(raw.progress) ? raw.progress : {};
  // action=import answers with the report itself; import_status nests it.
  const report = parseSources(isRecord(raw.report) ? raw.report : raw);
  return {
    jobId,
    status,
    progress: { vendor: text(p.vendor), sessionsTotal: count(p.sessionsTotal), sessionsDone: count(p.sessionsDone), newTurns: count(p.newTurns) },
    report: status === 'done' ? report : null,
    error: status === 'failed' ? text(raw.error, 'The import failed.') : null,
  };
}

/** A range of preview rows from `import_status` with offset and limit. */
export function parsePreviewPage(raw: unknown): { rows: PreviewRow[]; total: number } {
  const preview = isRecord(raw) && isRecord(raw.preview) ? raw.preview : null;
  if (!preview || !Array.isArray(preview.rows)) return { rows: [], total: 0 };
  const rows = preview.rows.filter(isRecord).flatMap((r) => {
    const sessionId = text(r.sessionId);
    if (!sessionId) return [];
    return [{
      vendor: text(r.vendor),
      sessionId,
      title: text(r.title) || 'Untitled chat',
      project: typeof r.project === 'string' && r.project ? r.project : null,
      newTurns: count(r.newTurns),
      firstMs: count(r.firstMs),
      lastMs: count(r.lastMs),
    }];
  });
  return { rows, total: count(preview.total) };
}

const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

/** The headline of one agent's card. */
export function vendorHeadline(v: VendorSource): string {
  if (!v.detected) return 'Not on this machine';
  if (v.sessionsFound === 0) return 'No chats yet';
  const fresh = v.newSessions + v.updatedSessions;
  return `${plural(fresh, 'new chat')} / ${plural(v.alreadyIndexed, 'turn')} already indexed`;
}

/** The detail line of one agent's card: chats found, new turns, chats that wait for a project. */
export function vendorDetail(v: VendorSource): string {
  if (!v.detected) return '';
  const parts = [`${plural(v.sessionsFound, 'chat')} found`, `${plural(v.newTurns, 'new turn')}`];
  if (v.unassignedSessions > 0) parts.push(`${plural(v.unassignedSessions, 'chat')} name no project`);
  return parts.join(' · ');
}

/** How far a running job is, as a fraction from 0 to 1. */
export function jobFraction(job: ImportJob | null): number {
  if (!job) return 0;
  if (job.status !== 'running') return 1;
  const { sessionsDone, sessionsTotal } = job.progress;
  return sessionsTotal > 0 ? Math.min(1, sessionsDone / sessionsTotal) : 0;
}

/** The line under the progress bar. */
export function jobLine(job: ImportJob, dryRun: boolean): string {
  if (job.status === 'failed') return job.error ?? 'The import failed.';
  if (job.status === 'done') {
    const r = job.report;
    const n = r?.newTurns ?? 0;
    return dryRun
      ? `Would import ${plural(n, 'new turn')}; ${plural(r?.alreadyIndexed ?? 0, 'turn')} already indexed.`
      : `Imported ${plural(n, 'new turn')}; ${plural(r?.alreadyIndexed ?? 0, 'turn')} already indexed.`;
  }
  const p = job.progress;
  return `${p.sessionsDone} of ${p.sessionsTotal} chats read${p.vendor ? ` (${p.vendor})` : ''}, ${plural(p.newTurns, 'new turn')} so far`;
}

/** The project a preview row lands in, short. */
export function previewPlace(row: PreviewRow): string {
  if (!row.project) return 'Unassigned';
  const parts = row.project.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? row.project;
}
