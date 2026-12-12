import { useEffect, useMemo, useState } from 'react';
import { useActiveConnection } from '../../activeConnection';
import { callTool } from '../../api';
import { parseCommitDetail } from '../../commitModel';
import { batchFiles, filesIntro, filesMatching, groupByFolder, treeFiles } from '../../fileAnswers';
import { filesOfPeriod, type PeriodCommit, type PeriodFile } from '../../historyFiles';
import { parseHistory, type HistoryCommit, type HistoryDay } from '../../historyModel';
import { UI_LOCALE } from '../../locale';
import { remoteToWeb, type RepoWeb } from '../../refLinks';
import { useQuery } from '../../store/hooks';
import { nodeFrom, pickEntry } from '../../symbolModel';
import Blade from '../../ui/Blade';
import Icon from '../../ui/Icon';
import Thinking from '../../ui/Thinking';
import ChangedFileTree from '../ChangedFileTree';
import { useTreeView } from '../TreeListToggle';
import Code from '../Code';
import { HashChip } from '../CommitView';
import '../../styles/answerViews.css';

/** At most this many commits of a period are read for their files: in one batch per repository, */
const MAX_COMMITS = 500;
/** or, from an ax without the batch, one call per commit for at most this many. */
const MAX_ONE_BY_ONE = 60;
const FIRST_DIFF = 20_000;

/** The files of the period's commits, read from the repository; null while reading. */
function usePeriodFiles(days: readonly HistoryDay[]): { files: PeriodFile[] | null; repo: RepoWeb | null } {
  const { id: connectionId } = useActiveConnection();
  const list = useMemo(() => days.flatMap((d) => d.commits).sort((a, b) => b.atMs - a.atMs).slice(0, MAX_COMMITS), [days]);
  const key = list.map((c) => c.hash).join(',');
  const [read, setRead] = useState<{ key: string; commits: PeriodCommit[] } | null>(null);
  useEffect(() => {
    let live = true;
    const one = async (c: HistoryCommit): Promise<PeriodCommit> => {
      try {
        const r = await callTool(connectionId, 'ax_history', { id: c.hash, diffChars: 1, ...(c.folder ? { folder: c.folder } : {}) });
        return { hash: c.hash, atMs: c.atMs, subject: c.subject, folder: c.folder, files: (r.isError ? null : parseCommitDetail(r.structuredContent))?.files ?? [] };
      } catch {
        return { hash: c.hash, atMs: c.atMs, subject: c.subject, folder: c.folder, files: [] };
      }
    };
    // One batch per repository (`ax_history ids`); an ax without it is asked commit by commit.
    void Promise.all(groupByFolder(list).map(async ([folder, commits]) => {
      try {
        const r = await callTool(connectionId, 'ax_history', { ids: commits.map((c) => c.hash), ...(folder ? { folder } : {}) });
        const batch = r.isError ? null : batchFiles(r.structuredContent);
        if (batch) return commits.map((c) => ({ hash: c.hash, atMs: c.atMs, subject: c.subject, folder: c.folder, files: batch.get(c.hash) ?? [] }));
      } catch { /* an older ax: one by one below */ }
      return Promise.all(commits.slice(0, MAX_ONE_BY_ONE).map(one));
    })).then((parts) => { if (live) setRead({ key, commits: parts.flat() }); });
    return () => { live = false; };
  }, [connectionId, key]); // eslint-disable-line react-hooks/exhaustive-deps
  const repo = useMemo(() => remoteToWeb(list.find((c) => c.remote)?.remote ?? null), [list]);
  const files = useMemo(() => (read && read.key === key ? filesOfPeriod(read.commits) : null), [read, key]);
  return { files, repo };
}

/** One commit's diff of one file, with old and new line numbers (Code renders a diff as DiffView). */
function FileDiff({ hash, folder, path }: { hash: string; folder: string | null; path: string }) {
  const [chars, setChars] = useState(FIRST_DIFF);
  const args = useMemo(() => ({ id: hash, diffChars: chars, path, ...(folder ? { folder } : {}) }), [hash, chars, path, folder]);
  const q = useQuery('ax_history', args, { maxAgeMs: 300_000 });
  const c = q.result && !q.result.isError ? parseCommitDetail(q.result.structuredContent) : null;
  if (q.loading && !c) return <Thinking label="Reading the diff" />;
  if (!c || c.diff === null) return <p className="hint">The diff is not there: this commit is not in the repository ax reads.</p>;
  if (!c.diff.trim()) return <p className="hint">No text changes in this file.</p>;
  return (
    <div className="av-diff" data-testid="file-diff">
      <Code text={c.diff} language="diff" />
      {c.truncated && (
        <button type="button" className="btn btn-subtle" onClick={() => setChars((n) => n * 4)}>
          <Icon name="unfold" /> Show more ({c.diff.length.toLocaleString(UI_LOCALE)} of {c.diffChars.toLocaleString(UI_LOCALE)} characters)
        </button>
      )}
    </div>
  );
}

/** A file of the period in a blade: every commit that changed it, newest first, each with its diff. */
function FileBlade({ file, repo, onClose }: { file: PeriodFile; repo: RepoWeb | null; onClose: () => void }) {
  return (
    <Blade title={file.path.split('/').pop() ?? file.path} subtitle={file.path} onClose={onClose} width="lg" testId="file-blade">
      <div className="av-file-commits">
        {file.commits.map((c) => (
          <section key={c.hash} className="av-file-commit" aria-label={`Commit ${c.hash.slice(0, 7)}`}>
            <h3 className="av-file-commit-head">
              <HashChip hash={c.hash} repo={repo} />
              <span className="av-subject">{c.subject}</span>
              <time className="av-when">{new Date(c.atMs).toLocaleString(UI_LOCALE, { dateStyle: 'medium', timeStyle: 'short' })}</time>
            </h3>
            <FileDiff hash={c.hash} folder={c.folder} path={file.path} />
          </section>
        ))}
      </div>
    </Blade>
  );
}

/**
 * "Welke bestanden heb ik gisteren gewijzigd?", "wat is er aan ledger.rs veranderd?": the files
 * of the period's commits in the shared tree (Tree | List, git status colours, +/−), each
 * opening its diff per commit in a blade. Only what the commits hold; nothing is written by a model.
 */
export function FilesAnswerView({ days, path, periodName, lang, shape = null }: { days: readonly HistoryDay[]; path: string | null; periodName: string; lang: 'nl' | 'en'; /** "als boom", "as a list": the tree opens in that view. */ shape?: 'tree' | 'list' | null }) {
  const { files, repo } = usePeriodFiles(days);
  const [, setMode] = useTreeView('history-answer');
  useEffect(() => {
    if (shape) setMode(shape);
  }, [shape, setMode]);
  const shown = useMemo(() => (files ? filesMatching(files, path) : null), [files, path]);
  const byPath = useMemo(() => new Map((shown ?? []).map((f) => [f.path, f])), [shown]);
  const [open, setOpen] = useState<PeriodFile | null>(null);
  if (shown === null) return <Thinking label="Reading the changed files" />;
  return (
    <div className="av av-files" data-testid="files-view">
      <p className="av-intro">{filesIntro(shown, path, periodName, lang)}</p>
      {shown.length > 0 && (
        <ChangedFileTree
          stateKey={`answer-files:${path ?? ''}:${shown.length}`}
          view="history-answer"
          labels={{ heading: 'Files changed in this period', open: 'Show the diff', changed: 'changed', notIncluded: 'Not changed in this period' }}
          files={treeFiles(shown)}
          onOpen={(f) => setOpen(byPath.get(f.path) ?? null)}
        />
      )}
      {open && <FileBlade file={open} repo={repo} onClose={() => setOpen(null)} />}
    </div>
  );
}

/** "Laat de code van record_payment zien": the symbol's source from the index, in colour with a copy button. */
export function CodeAnswerView({ symbol }: { symbol: string }) {
  const q = useQuery('ax_node', { name: symbol }, { maxAgeMs: 60_000 });
  const entry = useMemo(() => (q.result && !q.result.isError ? pickEntry(nodeFrom(q.result.structuredContent, q.result.text ?? ''), symbol) : null), [q.result, symbol]);
  if (q.loading && !entry) return <Thinking label={`Reading ${symbol}`} />;
  if (!entry?.source || entry.source.lines.length === 0) {
    return <p className="hint" data-testid="code-view-missing">ax has no source for “{symbol}” in its index{q.result?.isError ? `: ${q.result.text.split('\n')[0]}` : '.'}</p>;
  }
  const first = entry.source.lines[0]!.n;
  const last = entry.source.lines[entry.source.lines.length - 1]!.n;
  return (
    <div className="av av-code" data-testid="code-view">
      <p className="av-intro">
        <Icon name="symbol-method" /> <strong className="mono">{entry.hit.qualifiedName || entry.hit.name}</strong>
        {entry.hit.file && <span className="hint mono"> {entry.hit.file}:{first}–{last}</span>}
      </p>
      <Code text={entry.source.lines.map((l) => l.code).join('\n')} language={entry.hit.language} />
      {entry.source.truncated && <p className="hint">{entry.source.truncated}</p>}
    </div>
  );
}

const NO_DAYS: HistoryDay[] = [];

/** The same answer for a period given by its dates: ax reads the period's commits first. */
export function PeriodFilesAnswer({ since, until, filters, days: given = null, path, periodName, lang, shape = null }: { since: string | null; until: string | null; filters: Record<string, string>; /** The period's days when the page already read them. */ days?: readonly HistoryDay[] | null; path: string | null; periodName: string; lang: 'nl' | 'en'; shape?: 'tree' | 'list' | null }) {
  if (given) return <FilesAnswerView days={given} path={path} periodName={periodName} lang={lang} shape={shape} />;
  return <PeriodFilesRead since={since} until={until} filters={filters} path={path} periodName={periodName} lang={lang} shape={shape} />;
}

function PeriodFilesRead({ since, until, filters, path, periodName, lang, shape }: { since: string | null; until: string | null; filters: Record<string, string>; path: string | null; periodName: string; lang: 'nl' | 'en'; shape: 'tree' | 'list' | null }) {
  const now = new Date();
  const today = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-${String(now.getDate()).padStart(2, '0')}`;
  const args = useMemo(() => ({ since: since ?? '2000-01-01', until: until ?? today, limit: 2000, format: 'json', ...filters }), [since, until, today, JSON.stringify(filters)]); // eslint-disable-line react-hooks/exhaustive-deps
  const q = useQuery('ax_history', args, { maxAgeMs: 30_000 });
  const parsed = q.result && !q.result.isError ? parseHistory(q.result.structuredContent) : null;
  const days = parsed?.kind === 'overview' ? parsed.days : NO_DAYS;
  if (q.loading && !parsed) return <Thinking label="Reading the changed files" />;
  if (!parsed || parsed.kind !== 'overview') return <p className="hint">The history of that period could not be read.</p>;
  return <FilesAnswerView days={days} path={path} periodName={periodName} lang={lang} shape={shape} />;
}
