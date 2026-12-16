import { useMemo, useState } from 'react';
import { commitTreeRows, diffStat, type CommitTreeRow, parseCommitDetail, statBlocks, statusName, type CommitFile, type CommitView } from '../commitModel';
import { UI_LOCALE } from '../locale';
import { commitUrl, fileAtCommitUrl, findRefs, refSegments, remoteToWeb, shortSha, type Ref, type RepoWeb } from '../refLinks';
import { useQuery, useToast } from '../store/hooks';
import Blade from '../ui/Blade';
import Icon from '../ui/Icon';
import Thinking from '../ui/Thinking';
import Code from './Code';
import Markdown from './Markdown';
import { sortRows } from '../treeViewModel';
import { usePersistentState } from '../store/hooks';
import TreeListToggle, { useTreeView } from './TreeListToggle';
import '../styles/commit.css';

const count = (n: number) => n.toLocaleString(UI_LOCALE);
const FIRST_DIFF = 60_000;

/** A link that leaves AX Admin: a new tab, no opener. */
export function OutLink({ href, className, title, children, ...rest }: { href: string; className?: string; title?: string; children: React.ReactNode; 'aria-label'?: string; 'data-testid'?: string }) {
  return <a href={href} target="_blank" rel="noopener noreferrer" className={className} title={title} {...rest}>{children}</a>;
}

/** Pull requests, issues and work items as small chips that open on their forge. */
export function RefChips({ refs }: { refs: readonly Ref[] }) {
  if (refs.length === 0) return null;
  return (
    <span className="cm-refs">
      {refs.map((r) => {
        const icon = r.kind === 'pr' ? 'git-pull-request' : r.kind === 'workitem' ? 'checklist' : 'issues';
        const what = r.kind === 'pr' ? 'Pull request' : r.kind === 'workitem' ? 'Work item' : 'Issue';
        const body = <><Icon name={icon} />{r.label}</>;
        return r.url
          ? <OutLink key={`${r.kind}${r.number}`} href={r.url} className="cm-ref" title={`${what} ${r.number}: open on ${new URL(r.url).host}`}>{body}<Icon name="link-external" className="cm-ref-out" /></OutLink>
          : <span key={`${r.kind}${r.number}`} className="cm-ref cm-ref--plain" title={`${what} ${r.number} (the repository's web address is not known)`}>{body}</span>;
      })}
    </span>
  );
}

/**
 * A short commit hash, everywhere AX Admin shows a commit. With the repository's
 * remote known it links to the commit on its forge (GitHub, GitLab, Azure DevOps,
 * Bitbucket, …) in a new tab; with `onOpen` the hash opens the commit in AX Admin
 * and a small arrow beside it goes to the forge. Without a remote: the hash and a
 * button that copies it.
 */
export function HashChip({ hash, onOpen, repo }: { hash: string; onOpen?: (() => void) | null; repo?: RepoWeb | null }) {
  const short = shortSha(hash);
  const url = commitUrl(repo ?? null, hash);
  const host = url ? new URL(url).host : '';
  const out = url
    ? <OutLink href={url} className="cm-hash-out" title={`Commit ${hash} on ${host}`} aria-label={`Open commit ${short} on ${host}`}><Icon name="link-external" /></OutLink>
    : null;
  if (onOpen) {
    return (
      <span className="cm-hash-pair" data-testid="commit-hash">
        <button type="button" className="cm-hash" title={`Open commit ${hash}`} aria-label={`Open commit ${short}`} onClick={(ev) => { ev.stopPropagation(); onOpen(); }}><Icon name="git-commit" />{short}</button>
        {out ?? <CopyHash hash={hash} />}
      </span>
    );
  }
  return url
    ? <OutLink href={url} className="cm-hash" title={`Commit ${hash} on ${host}`} data-testid="commit-hash"><Icon name="git-commit" />{short}<Icon name="link-external" className="cm-ref-out" /></OutLink>
    : <span className="cm-hash-pair" data-testid="commit-hash"><span className="cm-hash" title={`${hash} (the repository's web address is not known)`}><Icon name="git-commit" />{short}</span><CopyHash hash={hash} /></span>;
}

function CopyHash({ hash }: { hash: string }) {
  const toast = useToast();
  return (
    <button type="button" className="cm-hash-out" title="Copy the full hash" aria-label={`Copy commit hash ${shortSha(hash)}`}
      onClick={(ev) => { ev.stopPropagation(); void navigator.clipboard?.writeText(hash).then(() => toast('ok', 'Hash copied'), () => toast('err', 'The hash could not be copied')); }}>
      <Icon name="copy" />
    </button>
  );
}

/** Text such as a commit subject, with its pull requests, issues and work items as links where they stand. */
export function RefText({ text, repo }: { text: string; repo: RepoWeb | null }) {
  const parts = useMemo(() => refSegments(text, repo), [text, repo]);
  return (
    <>
      {parts.map((p, i) => (p.ref?.url
        ? <OutLink key={i} href={p.ref.url} className="cm-inline-ref" title={`${p.ref.kind === 'pr' ? 'Pull request' : p.ref.kind === 'workitem' ? 'Work item' : 'Issue'} ${p.ref.number}: open on ${new URL(p.ref.url).host}`}>{p.text}</OutLink>
        : <span key={i}>{p.text}</span>))}
    </>
  );
}

function StatBar({ added, removed }: { added: number; removed: number }) {
  return (
    <span className="cm-stat" aria-label={`${added} lines added, ${removed} removed`}>
      <span className="cm-add">+{count(added)}</span>
      <span className="cm-del">−{count(removed)}</span>
      <span className="cm-blocks" aria-hidden="true">{statBlocks(added, removed).map((b, i) => <i key={i} className={`cm-block cm-block--${b}`} />)}</span>
    </span>
  );
}

function FileTree({ files, more, selected, onSelect, repo, hash }: { files: readonly CommitFile[]; more: number; selected: string | null; onSelect: (path: string) => void; repo: RepoWeb | null; hash: string }) {
  const [closed, setClosed] = useState<ReadonlySet<string>>(new Set());
  const [mode, setMode] = useTreeView('commit-files');
  const [sort, setSort] = usePersistentState<'path' | 'changes'>('tree-sort:commit-files', 'path');
  const listing = mode === 'list';
  const rows = useMemo<CommitTreeRow[]>(() => (listing
    ? sortRows(files, sort, (f) => f.added + f.removed).map((file) => ({ kind: 'file', key: file.path, depth: 0, name: file.path, file }))
    : commitTreeRows(files, closed)), [listing, files, sort, closed]);
  const flip = (path: string) => setClosed((c) => { const n = new Set(c); if (n.has(path)) n.delete(path); else n.add(path); return n; });
  return (
    <div className={`cm-tree${listing ? ' cm-tree--list' : ''}`}>
      <div className="cm-tree-view">
        <TreeListToggle mode={mode} onMode={setMode} label="Changed files" sorts={[{ key: 'path', label: 'By path' }, { key: 'changes', label: 'By changes' }]} sort={sort} onSort={setSort} />
      </div>
      {/* fixed-list: the files of one commit */}
      <ul className="cm-rows" role={listing ? 'list' : 'tree'} aria-label="Changed files">
        {rows.map((r) => {
          const pad = { paddingLeft: `${r.depth * 16 + (r.kind === 'folder' ? 6 : listing ? 8 : 24)}px` };
          if (r.kind === 'folder') {
            return (
              <li key={r.key} role="none">
                <button type="button" role="treeitem" aria-expanded={r.open} className="cm-row cm-folder" style={pad} onClick={() => flip(r.path)}>
                  <Icon name={r.open ? 'chevron-down' : 'chevron-right'} className="cm-chev" />
                  <Icon name={r.open ? 'folder-opened' : 'folder'} />
                  <span className="cm-name mono" title={r.path}>{r.label}</span>
                  <span className="cm-nums"><span className="cm-add">+{count(r.added)}</span> <span className="cm-del">−{count(r.removed)}</span></span>
                </button>
              </li>
            );
          }
          const f = r.file;
          const web = fileAtCommitUrl(repo, hash, f.path);
          return (
            <li key={r.key} role={listing ? undefined : 'none'} className={`cm-file-li${selected === f.path ? ' is-selected' : ''}`}>
              <button type="button" role={listing ? undefined : 'treeitem'} aria-selected={listing ? undefined : selected === f.path} aria-pressed={listing ? selected === f.path : undefined} className="cm-row cm-file" style={pad} title={`${f.oldPath ? `${f.oldPath} → ` : ''}${f.path}\nShow the diff of this file`} onClick={() => onSelect(f.path)}>
                <span className={`cm-status cm-status--${f.status ?? 'x'}`} title={statusName(f.status)} aria-label={statusName(f.status)}>{f.status ?? '•'}</span>
                {listing && f.path.includes('/')
                  ? <span className="cm-name mono"><span className="cm-dir">{f.path.slice(0, f.path.lastIndexOf('/') + 1)}</span>{f.path.slice(f.path.lastIndexOf('/') + 1)}</span>
                  : <span className="cm-name mono">{r.name}</span>}
                {f.binary ? <span className="cm-binary">binary</span> : <span className="cm-nums"><span className="cm-add">+{count(f.added)}</span> <span className="cm-del">−{count(f.removed)}</span></span>}
              </button>
              {web && <OutLink href={web} className="cm-file-out" title={`Open ${f.path} at ${hash.slice(0, 7)} on ${new URL(web).host}`}><Icon name="link-external" /></OutLink>}
            </li>
          );
        })}
        {more > 0 && <li className="cm-row cm-more hint">and {count(more)} more {more === 1 ? 'file' : 'files'}</li>}
      </ul>
    </div>
  );
}

/** The diff of one file, or of the whole commit, coloured, with "Show more" when it was cut. */
export function CommitDiff({ hash, folder, path }: { hash: string; folder: string | null; path: string | null }) {
  const [chars, setChars] = useState(FIRST_DIFF);
  const args = useMemo(() => ({ id: hash, diffChars: chars, ...(path ? { path } : {}), ...(folder ? { folder } : {}) }), [hash, chars, path, folder]);
  const q = useQuery('ax_history', args, { maxAgeMs: 300_000 });
  const c = q.result && !q.result.isError ? parseCommitDetail(q.result.structuredContent) : null;
  if (q.loading && !c) return <Thinking label="Reading the diff" />;
  if (!c || c.diff === null) return <p className="hint">The diff is not there: this commit is not in the repository ax reads.</p>;
  if (!c.diff.trim()) return <p className="hint">No text changes{path ? ' in this file' : ''}.</p>;
  return (
    <div className="cm-diff" data-testid="commit-diff">
      <Code text={c.diff} language="diff" />
      {c.truncated && (
        <button type="button" className="btn btn-subtle btn-sm" onClick={() => setChars((n) => n * 4)}>
          <Icon name="unfold" /> Show more ({count(c.diff.length)} of {count(c.diffChars)} characters)
        </button>
      )}
    </div>
  );
}

/**
 * A commit like a git UI: hash chip (linked to the forge), author and date, the
 * message as Markdown, trailers as people, pull requests and work items it
 * names, a diffstat bar, and the changed files as a tree; a file opens its diff.
 */
export function CommitPanel({ commit, folder = null, live = true }: { commit: CommitView; folder?: string | null; /** Diffs can be read from the repository. */ live?: boolean }) {
  const repo = useMemo(() => remoteToWeb(commit.remote), [commit.remote]);
  const refs = useMemo(() => findRefs(`${commit.subject}\n${commit.body}`, repo), [commit.subject, commit.body, repo]);
  const [selected, setSelected] = useState<string | null>(null);
  const total = diffStat(commit.files);
  return (
    <div className="cm" data-testid="commit-view">
      <header className="cm-head">
        <HashChip hash={commit.hash} repo={repo} />
        {commit.author && <span className="cm-who"><Icon name="account" />{commit.author}</span>}
        {commit.atMs && <time className="cm-when" dateTime={new Date(commit.atMs).toISOString()}>{new Date(commit.atMs).toLocaleString(UI_LOCALE, { dateStyle: 'medium', timeStyle: 'short' })}</time>}
        <RefChips refs={refs} />
      </header>
      <h3 className="cm-subject">{commit.subject}</h3>
      {commit.body && <div className="cm-body"><Markdown text={commit.body} urls /></div>}
      {commit.trailers.length > 0 && (
        <p className="cm-trailers">
          {commit.trailers.map((t, i) => <span key={i} className="cm-person" title={`${t.key}: ${t.name}${t.email ? ` <${t.email}>` : ''}`}><Icon name="person" />{t.name}<span className="cm-trailer-key">{t.key.replace(/-by$/i, '').replace(/-/g, ' ').toLowerCase()}</span></span>)}
        </p>
      )}
      {commit.files.length > 0 && (
        <section className="cm-files" aria-label="Changed files">
          <p className="cm-files-head">
            <strong>{count(commit.files.length + commit.moreFiles)} {commit.files.length + commit.moreFiles === 1 ? 'file' : 'files'} changed</strong>
            <StatBar added={total.added} removed={total.removed} />
            {live && selected && <button type="button" className="btn btn-subtle btn-sm" onClick={() => setSelected(null)}><Icon name="diff" /> Whole commit</button>}
          </p>
          <FileTree files={commit.files} more={commit.moreFiles} selected={selected} onSelect={(p) => setSelected((s) => (s === p ? null : p))} repo={repo} hash={commit.hash} />
        </section>
      )}
      {live && (
        <section className="cm-diff-wrap" aria-label={selected ? `Diff of ${selected}` : 'Diff of the commit'}>
          <p className="cm-files-head"><strong className="mono">{selected ?? 'All changes'}</strong></p>
          <CommitDiff hash={commit.hash} folder={folder} path={selected} />
        </section>
      )}
    </div>
  );
}

/** A commit in a blade, read by its hash from the project (or the folder History listed it in). */
export function CommitBlade({ hash, folder = null, onClose }: { hash: string; folder?: string | null; onClose: () => void }) {
  const args = useMemo(() => ({ id: hash, diffChars: 1, ...(folder ? { folder } : {}) }), [hash, folder]);
  const q = useQuery('ax_history', args, { maxAgeMs: 300_000 });
  const commit = q.result && !q.result.isError ? parseCommitDetail(q.result.structuredContent) : null;
  return (
    <Blade title={commit?.subject ?? `Commit ${hash.slice(0, 7)}`} {...(commit ? { subtitle: `Commit ${commit.short}` } : {})} onClose={onClose} width="lg" testId="commit-blade">
      {q.loading && !commit ? <Thinking label="Reading the commit" />
        : commit ? <CommitPanel commit={commit} folder={folder} />
          : <p className="hint">Commit {hash.slice(0, 7)} is not in the repository ax reads{q.result?.text ? `: ${q.result.text.split('\n')[0]}` : '.'}</p>}
    </Blade>
  );
}

/**
 * A commit memory in the Vault: the commit read from the repository when it is
 * there (status letters, author, links, diffs), else what the memory itself
 * holds, in the same view.
 */
export function MemoryCommit({ stored }: { stored: CommitView }) {
  const args = useMemo(() => ({ id: stored.hash, diffChars: 1 }), [stored.hash]);
  const q = useQuery('ax_history', args, { maxAgeMs: 300_000 });
  const live = q.result && !q.result.isError ? parseCommitDetail(q.result.structuredContent) : null;
  if (q.loading && !live) return <CommitPanel commit={stored} live={false} />;
  return <CommitPanel commit={live ? { ...live, turn: stored.turn } : stored} live={live !== null} />;
}
