import { useMemo, useState, type ReactNode } from 'react';
import { answerIntro, answerItems, gatherEvidence, parseModelAnswer, remoteOf, searchTerms, topicOf, type AnswerItem, type Evidence, type Lang, type Topic } from '../historyEvidence';
import { parseHistory, parseRecall, type HistoryAnswer, type MemoryHit } from '../historyModel';
import { UI_LOCALE } from '../locale';
import { memoryOf, sessionDetailFrom } from '../memoryModel';
import { remoteToWeb, type RepoWeb } from '../refLinks';
import { duration, timeAnswer, timeSpent } from '../historyTime';
import { useNavigation, useQuery } from '../store/hooks';
import type { SessionLinks } from '../useSessionLinks';
import Blade from '../ui/Blade';
import Icon from '../ui/Icon';
import Thinking from '../ui/Thinking';
import { CommitBlade, HashChip, OutLink, RefChips } from './CommitView';
import Markdown from './Markdown';
import type { ModelReply } from './ModelAnswer';
import SessionLink from './SessionLink';

const SEARCHES = 4;
const AS_JSON = { format: 'json' } as const;

function readHistory(result: { isError: boolean; structuredContent: unknown } | null): HistoryAnswer | null {
  return result && !result.isError ? parseHistory(result.structuredContent) : null;
}

/** The evidence for a question: one search per topic word (both languages) and the memories, merged. */
export function useEvidence(question: string, bounds: Record<string, string>, filters: Record<string, string>, base: { result: { isError: boolean; structuredContent: unknown } | null; loading: boolean }, memories: readonly MemoryHit[], memoriesLoading: boolean) {
  const topic = useMemo(() => topicOf(question), [question]);
  const terms = useMemo(() => searchTerms(topic, SEARCHES), [topic]);
  const key = JSON.stringify([bounds, filters]);
  const argsAt = (i: number) => (terms[i] ? { query: terms[i], limit: 20, ...AS_JSON, ...bounds, ...filters } : null);
  /* eslint-disable react-hooks/exhaustive-deps */
  const a0 = useMemo(() => argsAt(0), [terms, key]);
  const a1 = useMemo(() => argsAt(1), [terms, key]);
  const a2 = useMemo(() => argsAt(2), [terms, key]);
  const a3 = useMemo(() => argsAt(3), [terms, key]);
  const recallArgs = useMemo(() => (terms.length ? { query: topic.terms.slice(0, 8).join(' '), limit: 20, ...bounds } : null), [topic, key]);
  /* eslint-enable react-hooks/exhaustive-deps */
  const q = [useQuery('ax_history', a0, { maxAgeMs: 30_000 }), useQuery('ax_history', a1, { maxAgeMs: 30_000 }), useQuery('ax_history', a2, { maxAgeMs: 30_000 }), useQuery('ax_history', a3, { maxAgeMs: 30_000 })];
  const recall = useQuery('ax_recall', recallArgs, { maxAgeMs: 30_000 });
  const waiting = base.loading || memoriesLoading || q.some((x) => x.loading) || recall.loading;
  const results = [base.result, ...q.map((x) => x.result)];
  const extraMemories = recall.result && !recall.result.isError ? parseRecall(recall.result.structuredContent) : [];
  const stamp = results.map((r) => (r ? 1 : 0)).join('') + String(extraMemories.length) + String(memories.length);
  const remote = useMemo(() => remoteOf(results.map((r) => (r && !r.isError ? r.structuredContent : null))), [stamp]); // eslint-disable-line react-hooks/exhaustive-deps
  const evidence = useMemo(() => {
    if (waiting) return [];
    const answers = results.map(readHistory);
    const seen = new Set<string>();
    const mems = [...memories, ...extraMemories].filter((m) => (seen.has(m.id) ? false : (seen.add(m.id), true)));
    return gatherEvidence(topic, answers, mems, remote);
  }, [waiting, stamp, topic, remote]); // eslint-disable-line react-hooks/exhaustive-deps
  const repo = useMemo(() => remoteToWeb(remote), [remote]);
  return { topic, evidence, waiting, remote, repo };
}

const KIND_ICON: Record<Evidence['kind'], string> = { turn: 'comment', commit: 'git-commit', chat: 'comment-discussion', memory: 'lightbulb' };
const KIND_LABEL: Record<Evidence['kind'], string> = { turn: 'Agent turn', commit: 'Commit', chat: 'Chat', memory: 'Memory' };
const date = (ms: number) => (ms ? new Date(ms).toLocaleDateString(UI_LOCALE, { day: 'numeric', month: 'short', year: 'numeric' }) : '');

/** Small numbered chips that jump to their source card. */
function Cites({ cites, onCite }: { cites: readonly number[]; onCite: (n: number) => void }) {
  if (cites.length === 0) return null;
  return (
    <span className="ga-cites">
      {cites.map((n) => <button key={n} type="button" className="ga-cite" aria-label={`Source ${n}`} title={`Show source ${n}`} onClick={() => onCite(n)}>{n}</button>)}
    </span>
  );
}

/** What opens from a source: a commit, a chat or a turn in a blade. */
type Open = { kind: 'commit'; hash: string } | { kind: 'chat'; session: string; at: number; snippet: string } | { kind: 'turn'; id: string } | null;

/** One source card: kind, date, what it says, and every place it links to. */
function SourceCard({ e, repo, links, onOpen, flash }: { e: Evidence; repo: RepoWeb | null; links: SessionLinks; onOpen: (o: Open) => void; flash: boolean }) {
  const nav = useNavigation();
  return (
    <li id={`ga-source-${e.n}`} className={`ga-source ga-source--${e.kind}${flash ? ' is-flash' : ''}`} data-testid="answer-source">
      <span className="ga-num" aria-hidden="true">{e.n}</span>
      <div className="ga-source-body">
        <p className="ga-source-head">
          <Icon name={KIND_ICON[e.kind]} />
          <span className="ga-kind">{e.memoryKind && e.kind === 'memory' ? e.memoryKind : KIND_LABEL[e.kind]}</span>
          {e.atMs > 0 && <time className="hint" dateTime={new Date(e.atMs).toISOString()}>{date(e.atMs)}</time>}
          {e.kind === 'commit' && <HashChip hash={e.id} onOpen={() => onOpen({ kind: 'commit', hash: e.id })} />}
          {e.session && <SessionLink id={e.session} max={40} onOpen={() => onOpen({ kind: 'chat', session: e.session!, at: e.atMs, snippet: e.title })} action="Show the chat" />}
          <RefChips refs={e.refs} />
        </p>
        <p className="ga-source-title">
          {e.kind === 'turn' ? <button type="button" className="ga-link" onClick={() => onOpen({ kind: 'turn', id: e.id })}>{e.title}</button>
            : e.kind === 'memory' && links.canVault ? <button type="button" className="ga-link" onClick={() => links.toMemory(e.id)}>{e.title}</button>
              : e.title}
        </p>
        {e.outcome && e.kind !== 'chat' && <p className="ga-source-text hint">{e.outcome}</p>}
        {(e.files.length > 0 || e.commits.length > 0) && (
          <p className="ga-source-links">
            {e.commits.filter((c) => c !== e.id).slice(0, 4).map((c) => <HashChip key={c} hash={c} onOpen={() => onOpen({ kind: 'commit', hash: c })} />)}
            {e.files.slice(0, 5).map((f) => <button key={f} type="button" className="ga-file mono" title={`Open ${f} on the Files page`} onClick={() => nav.go('code-files', f)}><Icon name="file" />{f.split('/').pop()}</button>)}
            {e.files.length > 5 && <span className="hint">+{e.files.length - 5} more</span>}
          </p>
        )}
      </div>
    </li>
  );
}

/** A chat in a blade: the hit, and the chat's turns as request and answer. */
function ChatBlade({ session, snippet, links, onClose }: { session: string; snippet: string; links: SessionLinks; onClose: () => void }) {
  const q = useQuery('ax_sessions', { action: 'get', id: session }, { maxAgeMs: 60_000 });
  const detail = q.result && !q.result.isError ? sessionDetailFrom(q.result.structuredContent) : null;
  const turns = (detail?.memories ?? []).filter((m) => m.kind === 'turn').sort((a, b) => (a.updatedAt ?? 0) - (b.updatedAt ?? 0));
  return (
    <Blade title="Chat" onClose={onClose} width="lg" testId="chat-blade" meta={<SessionLink id={session} max={60} onOpen={links.canSession ? () => links.toSession(session) : null} />}>
      <blockquote className="ga-hit">{snippet}</blockquote>
      {q.loading ? <Thinking label="Reading the chat" /> : turns.length === 0 ? <p className="hint">ax kept no requests and answers of this chat.</p> : (
        <ol className="ga-turns">
          {/* fixed-list: the turns of one chat */}
          {turns.map((t) => (
            <li key={t.id} className="ga-turn">
              <p className="ga-turn-q"><Icon name="account" />{t.title}</p>
              {t.body && <div className="ga-turn-a"><Markdown text={t.body} /></div>}
            </li>
          ))}
        </ol>
      )}
      <p className="ga-blade-actions">
        {links.canSession && <button type="button" className="btn btn-secondary btn-sm" onClick={() => links.toSession(session)}><Icon name="comment-discussion" /> Open session</button>}
        {links.canLog && <button type="button" className="btn btn-subtle btn-sm" onClick={() => links.toLog(session)}><Icon name="output" /> Its calls</button>}
      </p>
    </Blade>
  );
}

/** One agent turn in a blade: its request and answer. */
function TurnBlade({ id, links, onClose }: { id: string; links: SessionLinks; onClose: () => void }) {
  const q = useQuery('ax_memory_manage', { action: 'get', id }, { maxAgeMs: 60_000 });
  const m = memoryOf(q.result?.structuredContent);
  return (
    <Blade title={m?.title ?? 'Agent turn'} onClose={onClose} width="lg" testId="turn-blade" meta={m?.sessionId ? <SessionLink id={m.sessionId} max={60} onOpen={links.canSession ? () => links.toSession(m.sessionId as string) : null} /> : undefined}>
      {q.loading ? <Thinking label="Reading the turn" /> : m ? <div className="ga-turn-a"><Markdown text={m.body ?? ''} /></div> : <p className="hint">This turn is not in the memory (any more).</p>}
      {links.canVault && <p className="ga-blade-actions"><button type="button" className="btn btn-subtle btn-sm" onClick={() => links.toMemory(id)}><Icon name="database" /> Open in the Vault</button></p>}
    </Blade>
  );
}

/** The blade a click opened, if any. */
export function SourceBlade({ open, links, onClose }: { open: Open; links: SessionLinks; onClose: () => void }) {
  if (!open) return null;
  if (open.kind === 'commit') return <CommitBlade hash={open.hash} onClose={onClose} />;
  if (open.kind === 'chat') return <ChatBlade session={open.session} snippet={open.snippet} links={links} onClose={onClose} />;
  return <TurnBlade id={open.id} links={links} onClose={onClose} />;
}

export type { Open };

/**
 * The answer as a list of what was done, each line with numbered citations, and
 * the sources under it as cards that link to their chat, commit, pull request,
 * files or memory. With the model on its bullets are used; else the page's own.
 */
export function GroundedAnswer({ topic, evidence, lang, model, repo, links }: { topic: Topic; evidence: readonly Evidence[]; lang: Lang; model: ModelReply | null; repo: RepoWeb | null; links: SessionLinks }) {
  const [open, setOpen] = useState<Open>(null);
  const [flash, setFlash] = useState<number | null>(null);
  const own: AnswerItem[] = useMemo(() => answerItems(evidence), [evidence]);
  const modelLines = useMemo(() => (model && model.text ? parseModelAnswer(model.text, evidence.length) : null), [model, evidence.length]);
  const cite = (n: number) => {
    setFlash(n);
    document.getElementById(`ga-source-${n}`)?.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
    window.setTimeout(() => setFlash((f) => (f === n ? null : f)), 1400);
  };
  let body: ReactNode;
  if (modelLines) {
    const paras = modelLines.filter((l) => !l.bullet);
    body = (
      <>
        {/* fixed-list: the model's first paragraph */}
        {paras.slice(0, 1).map((l, i) => <p key={i} className="ga-intro">{l.text}<Cites cites={l.cites} onCite={cite} /></p>)}
        <ul className="ga-items" data-testid="answer-items">
          {/* fixed-list: the bullets of one answer, at most a few */}
          {modelLines.filter((l) => l.bullet).map((l, i) => <li key={i}><Markdown text={l.text} className="ga-item-text" /><Cites cites={l.cites} onCite={cite} /></li>)}
        </ul>
        {paras.slice(1).map((l, i) => <p key={`p${i}`} className="ga-outro hint">{l.text}</p>)}
      </>
    );
  } else {
    body = (
      <>
        <p className="ga-intro">{answerIntro(topic, own, lang)}</p>
        {own.length > 0 && (
          <ul className="ga-items" data-testid="answer-items">
            {/* fixed-list: at most eight answer items */}
            {own.map((item, i) => <li key={i}><span className="ga-item-text">{item.text}</span><Cites cites={item.cites} onCite={cite} /></li>)}
          </ul>
        )}
      </>
    );
  }
  return (
    <div className="ga" data-testid="grounded-answer" data-done={!model || model.phase === 'done'}>
      {body}
      {evidence.length > 0 && (
        <details className="ga-sources" open>
          <summary>{evidence.length} {evidence.length === 1 ? 'source' : 'sources'}{repo && <span className="hint"> · links open on <OutLink href={repo.url}>{new URL(repo.url).host}</OutLink></span>}</summary>
          <ol className="ga-source-list">
            {evidence.map((e) => <SourceCard key={e.n} e={e} repo={repo} links={links} onOpen={setOpen} flash={flash === e.n} />)}
          </ol>
        </details>
      )}
      <SourceBlade open={open} links={links} onClose={() => setOpen(null)} />
    </div>
  );
}

/**
 * The answer to "how much time…": worked out from the request times of the
 * period's chats, never guessed. Shows the total, how it was worked out, and the
 * time per chat (linked) and per agent.
 */
export function TimeSpentAnswer({ since, until, periodName, lang, filters, links }: { since: string | null; until: string | null; periodName: string; lang: Lang; filters: Record<string, string>; links: SessionLinks }) {
  const now = new Date();
  const today = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-${String(now.getDate()).padStart(2, '0')}`;
  const args = useMemo(() => ({ since: since ?? '2000-01-01', until: until ?? today, limit: 2000, ...AS_JSON, ...filters }), [since, until, today, JSON.stringify(filters)]); // eslint-disable-line react-hooks/exhaustive-deps
  const q = useQuery('ax_history', args, { maxAgeMs: 30_000 });
  const answer = readHistory(q.result);
  const [open, setOpen] = useState<Open>(null);
  const t = useMemo(() => (answer?.kind === 'overview' ? timeSpent(answer.days) : null), [answer]);
  if (q.loading && !t) return <Thinking label="Adding up the time" />;
  if (!t) return <p className="hint">The history of that period could not be read.</p>;
  const said = timeAnswer(t, periodName, lang);
  const clock = (ms: number) => new Date(ms).toLocaleTimeString(UI_LOCALE, { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' });
  return (
    <div className="ga ga-time" data-testid="time-answer" data-done="true">
      <p className="ga-intro"><strong>{said.headline}</strong></p>
      {said.method && <p className="hint ga-method"><Icon name="info" /> {said.method}</p>}
      {t.agents.length > 1 && <p className="ga-agents">{t.agents.map((a) => <span key={a.agent} className="ga-agent"><Icon name="hubot" />{a.agent} <strong>{duration(a.ms, lang)}</strong></span>)}</p>}
      {t.chats.length > 0 && (
        <ol className="ga-time-list">
          {/* fixed-list: the chats of one period, longest first */}
          {t.chats.slice(0, 12).map((c) => (
            <li key={`${c.chat.project}|${c.chat.session}`}>
              <strong className="ga-dur">{duration(c.ms, lang)}</strong>
              <SessionLink id={c.chat.session} hint={c.chat.title} max={56} onOpen={() => setOpen({ kind: 'chat', session: c.chat.session, at: c.lastMs, snippet: c.chat.title ?? '' })} action="Show the chat" />
              <span className="hint">{c.requests} {c.requests === 1 ? 'request' : 'requests'} · {clock(c.firstMs)}–{clock(c.lastMs)}{c.chat.agent ? ` · ${c.chat.agent}` : ''}</span>
            </li>
          ))}
          {t.chats.length > 12 && <li className="hint">and {t.chats.length - 12} shorter chats</li>}
        </ol>
      )}
      <SourceBlade open={open} links={links} onClose={() => setOpen(null)} />
    </div>
  );
}
