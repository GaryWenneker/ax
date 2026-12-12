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
