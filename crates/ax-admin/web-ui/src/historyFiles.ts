// "Which files changed today?": answered from the real commits of the period,
// never written by a model. Pure, so it is tested with node.

import type { CommitFile, FileStatus } from './commitModel.ts';

const FILE_QUESTION = /\b(welke|wat voor|which|what)\s+(bestanden|files?|bestand)\b|\b(bestanden|files)\b.*\b(aangepast|gewijzigd|veranderd|aangeraakt|bewerkt|toegevoegd|verwijderd|changed|modified|touched|edited|added|deleted)\b|\b(gewijzigde|aangepaste|changed|modified)\s+(bestanden|files)\b/i;

/** The question asks which files changed. */
export function isFileQuestion(text: string): boolean {
  return FILE_QUESTION.test(text);
}

/** One commit of the period with its changed files. */
export interface PeriodCommit {
  hash: string;
  atMs: number;
  subject: string;
  folder: string | null;
  files: CommitFile[];
}

/** One file over the period: its overall status, line counts and the commits that touched it, newest first. */
export interface PeriodFile extends CommitFile {
  commits: { hash: string; atMs: number; subject: string; folder: string | null }[];
}

/**
 * Every file the period's commits changed, once: added when its first commit in
 * the period added it, deleted when its last one deleted it, renamed when a
 * commit renamed it, else modified; lines summed. Sorted by path.
 */
export function filesOfPeriod(commits: readonly PeriodCommit[]): PeriodFile[] {
  const byPath = new Map<string, PeriodFile & { first: FileStatus | null; last: FileStatus | null; firstAt: number; lastAt: number }>();
  for (const c of [...commits].sort((a, b) => a.atMs - b.atMs)) {
    for (const f of c.files) {
      const key = `${c.folder ?? ''}|${f.path}`;
      const old = byPath.get(key);
      const ref = { hash: c.hash, atMs: c.atMs, subject: c.subject, folder: c.folder };
      if (!old) {
        byPath.set(key, { ...f, commits: [ref], first: f.status, last: f.status, firstAt: c.atMs, lastAt: c.atMs });
      } else {
        old.added += f.added;
        old.removed += f.removed;
        old.binary ||= f.binary;
        old.oldPath ??= f.oldPath;
        old.last = f.status;
        old.lastAt = c.atMs;
        old.commits.unshift(ref);
      }
    }
  }
  return [...byPath.values()].map(({ first, last, firstAt: _f, lastAt: _l, ...f }) => {
    let status: FileStatus | null = 'M';
    if (last === 'D') status = 'D';
    else if (first === 'A') status = 'A';
    else if (first === 'R' || last === 'R') status = 'R';
    else if (first === null && last === null) status = null;
    return { ...f, status };
  }).sort((a, b) => a.path.localeCompare(b.path));
}

/** The line above the list, in the question's language. */
export function filesHeadline(files: readonly PeriodFile[], commits: number, periodName: string, lang: 'nl' | 'en'): string {
  const n = files.length;
  const added = files.filter((f) => f.status === 'A').length;
  const deleted = files.filter((f) => f.status === 'D').length;
  if (n === 0) {
    return lang === 'nl'
      ? `${periodName} is er in de commits geen bestand aangepast.`
      : `${periodName} no commit changed a file.`;
  }
  const extra = lang === 'nl'
    ? [added ? `${added} nieuw` : '', deleted ? `${deleted} verwijderd` : ''].filter(Boolean).join(', ')
    : [added ? `${added} added` : '', deleted ? `${deleted} deleted` : ''].filter(Boolean).join(', ');
  return lang === 'nl'
    ? `${periodName} ${n === 1 ? 'is 1 bestand' : `zijn ${n} bestanden`} aangepast in ${commits} ${commits === 1 ? 'commit' : 'commits'}${extra ? ` (${extra})` : ''}:`
    : `${periodName} ${n === 1 ? '1 file' : `${n} files`} changed in ${commits} ${commits === 1 ? 'commit' : 'commits'}${extra ? ` (${extra})` : ''}:`;
}
