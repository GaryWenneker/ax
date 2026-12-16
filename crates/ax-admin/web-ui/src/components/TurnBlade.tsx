import { useCallback, useEffect, useMemo, useState } from 'react';
import { diffStat, parseCommitDetail, type CommitView } from '../commitModel';
import { UI_LOCALE } from '../locale';
import { memoryOf } from '../memoryModel';
import { remoteToWeb } from '../refLinks';
import { useQuery } from '../store/hooks';
import { parseTurnBody, turnTitle, type TurnSections } from '../turnMemoryModel';
import { unwrapMessage } from '../envelopeModel';
import type { SessionLinks } from '../useSessionLinks';
import type { ChangedFile } from '../chatMemoryModel';
import Blade from '../ui/Blade';
import Icon from '../ui/Icon';
import Thinking from '../ui/Thinking';
import HoverCard from './answer/HoverCard';
import ChangedFileTree from './ChangedFileTree';
import { CommitDiff, HashChip, RefText } from './CommitView';
import Markdown from './Markdown';
import { RequestView } from './TurnMemoryView';
import SessionLink from './SessionLink';
import '../styles/turnBlade.css';

const AGENTS = ['claude', 'codex', 'cursor', 'copilot', 'gemini', 'windsurf', 'cline'];
const count = (n: number) => n.toLocaleString(UI_LOCALE);
const when = (ms: number) => new Date(ms).toLocaleString(UI_LOCALE, { dateStyle: 'medium', timeStyle: 'short' });

function agentOf(tags: readonly string[], source: string): string | null {
  const word = [...tags, source].map((t) => t.toLowerCase().replace(/^agent:/, '')).find((t) => AGENTS.includes(t));
  return word ? `${word[0]!.toUpperCase()}${word.slice(1)}` : null;
}

/** Reads one commit (files with line counts, remote) and hands it up once it is there. */
function useCommit(hash: string, onDetail: (hash: string, c: CommitView) => void) {
  const args = useMemo(() => ({ id: hash, diffChars: 1 }), [hash]);
  const q = useQuery('ax_history', args, { maxAgeMs: 300_000 });
  const c = q.result && !q.result.isError ? parseCommitDetail(q.result.structuredContent) : null;
  useEffect(() => { if (c) onDetail(hash, c); }, [c?.hash]); // eslint-disable-line react-hooks/exhaustive-deps
  return { c, loading: q.loading };
}

/** One commit: hash (to the forge), title, branch, and a hover card with its author, date and size. */
function CommitRow({ hash, subject, branch, onDetail }: { hash: string; subject: string; branch: string | null; onDetail: (hash: string, c: CommitView) => void }) {
  const { c } = useCommit(hash, onDetail);
  const repo = useMemo(() => remoteToWeb(c?.remote ?? null), [c?.remote]);
  const stat = c ? diffStat(c.files) : null;
  const card = () => (
    <span className="tb-card">
      <strong>{c?.subject ?? subject}</strong>
      {c ? (
        <>
          <span className="tb-card-line">{c.author && <><Icon name="account" />{c.author}</>}{c.atMs && <time dateTime={new Date(c.atMs).toISOString()}>{when(c.atMs)}</time>}</span>
          <span className="tb-card-line">{count(c.files.length + c.moreFiles)} {c.files.length + c.moreFiles === 1 ? 'file' : 'files'}{stat && <> · <span className="cm-add">+{count(stat.added)}</span> <span className="cm-del">−{count(stat.removed)}</span></>}</span>
        </>
      ) : <span className="hint">Not in the repository ax reads.</span>}
    </span>
  );
  return (
    <li className="tb-commit" data-testid="turn-commit">
      <HoverCard label={`Commit ${hash}`} trigger={<HashChip hash={c?.hash ?? hash} repo={repo} />} card={card} />
      <span className="tb-commit-subject"><RefText text={c?.subject || subject} repo={repo} /></span>
      {branch && <span className="tb-branch mono" title={`Pushed to ${branch}`}><Icon name="git-branch" />{branch}</span>}
    </li>
  );
}

function Section({ title, icon, children, testId, extra }: { title: string; icon: string; children: React.ReactNode; testId: string; extra?: React.ReactNode }) {
  return (
    <section className="tb-section" aria-label={title} data-testid={testId}>
      <h3 className="tb-heading"><Icon name={icon} />{title}{extra}</h3>
      {children}
    </section>
  );
}

/** The sections of a turn: request, answer, commits and files, each once; empty ones are left out. */
export function TurnSectionsView({ t, onOpenFile, details, onDetail, selected }: {
  t: TurnSections;
  onOpenFile: (path: string) => void;
  details: ReadonlyMap<string, CommitView>;
  onDetail: (hash: string, c: CommitView) => void;
  selected: string | null;
}) {
  // Line counts and statuses from the commits where the repository has them.
  const files: ChangedFile[] = useMemo(() => t.files.map((f) => {
    let status = f.status;
    let added: number | null = null;
    let removed: number | null = null;
    for (const c of details.values()) {
      const cf = c.files.find((x) => x.path === f.path);
      if (!cf) continue;
      status = status ?? cf.status;
      added = (added ?? 0) + cf.added;
      removed = (removed ?? 0) + cf.removed;
    }
    return { path: f.path, memoryId: '', status, added, removed };
  }), [t.files, details]);
  const holder = selected ? [...details.values()].find((c) => c.files.some((f) => f.path === selected)) ?? null : null;
  return (
    <>
      {t.request && (
        <Section title="Request" icon="account" testId="turn-request">
          <RequestView request={t.request} />
        </Section>
      )}
      {t.outcome && (
        <Section title="Answer" icon="comment" testId="turn-outcome">
          <div className="tb-outcome"><Markdown text={t.outcome} /></div>
        </Section>
      )}
      {t.commits.length > 0 && (
        <Section title={t.commits.length === 1 ? 'Commit' : `Commits (${count(t.commits.length)})`} icon="git-commit" testId="turn-commits">
          <ul className="tb-commits">
            {/* fixed-list: the commits of one turn */}
            {t.commits.map((c) => <CommitRow key={c.hash} hash={c.hash} subject={c.subject} branch={t.branch} onDetail={onDetail} />)}
          </ul>
        </Section>
      )}
      {files.length > 0 && (
        <Section title={`Files (${count(files.length + t.moreFiles)})`} icon="files" testId="turn-files">
          <ChangedFileTree files={files} stateKey={`turn:${t.request.slice(0, 40)}`} view="turn-files" onOpen={(f) => onOpenFile(f.path)} labels={{ heading: 'Files changed in this turn', open: 'Show the diff of this file', changed: 'changed', notIncluded: 'Not changed in this turn' }} />
          {t.moreFiles > 0 && <p className="hint">and {count(t.moreFiles)} more {t.moreFiles === 1 ? 'file' : 'files'} the turn did not list</p>}
          {selected && (
            <div className="tb-diff" data-testid="turn-diff">
              <p className="tb-diff-head"><Icon name="diff" /><span className="mono">{selected}</span><button type="button" className="btn btn-subtle btn-sm" onClick={() => onOpenFile(selected)} aria-label="Close the diff"><Icon name="close" /></button></p>
              {holder ? <CommitDiff hash={holder.hash} folder={null} path={selected} />
                : <p className="hint">This change was not committed in this turn, so there is no diff to show.</p>}
            </div>
          )}
        </Section>
      )}
    </>
  );
}

/** One agent turn in a blade: a header with when, who and where, then its sections. */
export default function TurnBlade({ id, links, onClose }: { id: string; links: SessionLinks; onClose: () => void }) {
  const q = useQuery('ax_memory_manage', { action: 'get', id }, { maxAgeMs: 60_000 });
  const m = memoryOf(q.result?.structuredContent);
  const t = useMemo(() => parseTurnBody(m?.body ?? ''), [m?.body]);
  const [details, setDetails] = useState<ReadonlyMap<string, CommitView>>(new Map());
  const onDetail = useCallback((hash: string, c: CommitView) => setDetails((d) => (d.get(hash) === c ? d : new Map(d).set(hash, c))), []);
  const [selected, setSelected] = useState<string | null>(null);
  const title = turnTitle(unwrapMessage(t.request).text) || m?.title || 'Agent turn';
  const at = m?.updatedAt ?? m?.createdAt ?? null;
  const agent = m ? agentOf(m.tags, m.source) : null;
  // The chat the body names is where the turn happened; the memory's session is where ax stored it.
  const chat = t.chat?.id ?? null;
  const session = m?.sessionId ?? null;
  const meta = m ? (
    <span className="tb-meta" data-testid="turn-meta">
      {at && <span className="tb-chip"><Icon name="calendar" /><time dateTime={new Date(at).toISOString()}>{when(at)}</time></span>}
      {agent && <span className="tb-chip"><Icon name="hubot" />{agent}</span>}
      {chat && <span className="tb-chip tb-chip--link"><Icon name="comment-discussion" /><SessionLink id={chat} max={48} action="Open the chat" onOpen={links.canSession ? () => links.toSession(chat) : null} />{t.chat?.turn != null && <span className="hint">turn {t.chat.turn}</span>}</span>}
      {session && session !== chat && <span className="tb-chip tb-chip--link"><Icon name="history" /><SessionLink id={session} max={40} action="Open the ax session" onOpen={links.canSession ? () => links.toSession(session) : null} /></span>}
      {links.canVault && <button type="button" className="btn btn-subtle btn-sm tb-vault" onClick={() => links.toMemory(id)}><Icon name="database" /> Open in the Vault</button>}
    </span>
  ) : undefined;
  return (
    <Blade title={title} onClose={onClose} width="lg" testId="turn-blade" meta={meta}>
      <div className="tb">
        {q.loading && !m ? <Thinking label="Reading the turn" />
          : m ? <TurnSectionsView t={t} details={details} onDetail={onDetail} selected={selected} onOpenFile={(p) => setSelected((s) => (s === p ? null : p))} />
            : <p className="hint">This turn is not in the memory (any more).</p>}
      </div>
    </Blade>
  );
}
