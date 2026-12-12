import { useMemo, useState } from 'react';
import { periodRows, prGroups, sortRows, treeOf, type ChatRow, type CommitRow, type PeriodRow, type PrRef, type Shape, type SortKey } from '../../answerViews';
import { parseCommitDetail } from '../../commitModel';
import { parseHistory, type HistoryDay } from '../../historyModel';
import { UI_LOCALE } from '../../locale';
import { useQuery } from '../../store/hooks';
import Icon from '../../ui/Icon';
import Thinking from '../../ui/Thinking';
import { HashChip, OutLink, RefText } from '../CommitView';
import SessionLink from '../SessionLink';
import HoverCard from './HoverCard';
import '../../styles/answerViews.css';

const time = (ms: number) => new Date(ms).toLocaleTimeString(UI_LOCALE, { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' });
const dayName = (day: string) => new Date(`${day}T12:00:00`).toLocaleDateString(UI_LOCALE, { weekday: 'short', day: 'numeric', month: 'short' });
const when = (r: { day: string; atMs: number }) => `${dayName(r.day)} ${time(r.atMs)}`;
const folderName = (path: string | null) => (path ? path.replace(/\/+$/, '').split('/').pop() || path : '');
const plural = (n: number, one: string, many = `${one}s`) => `${n.toLocaleString(UI_LOCALE)} ${n === 1 ? one : many}`;

/** The agent of a chat as an outline badge with its own icon; no badge when ax does not know it. */
export function AgentBadge({ agent }: { agent: string | null }) {
  if (!agent) return null;
  const icon = /claude/i.test(agent) ? 'sparkle' : /codex|openai/i.test(agent) ? 'terminal' : /cursor/i.test(agent) ? 'inspect' : /copilot/i.test(agent) ? 'copilot' : 'hubot';
  return <span className="av-badge" data-testid="agent-badge"><Icon name={icon} /> {agent}</span>;
}

/** A session's card: agent, folder, requests and the time span, only what the chat holds. */
export function SessionCard({ chat }: { chat: ChatRow }) {
  return (
    <span className="hcard-body" data-testid="session-card">
      <span className="hcard-title">{chat.title}</span>
      <span className="hcard-meta">
        <AgentBadge agent={chat.agent} />
        {chat.folder && <span><Icon name="folder" /> {folderName(chat.folder)}</span>}
        <span>{plural(chat.turns.length, 'request')}</span>
        {chat.turns.length > 0 && <span>{dayName(chat.day)} {time(chat.firstMs)}{chat.firstMs !== chat.atMs ? ` – ${time(chat.atMs)}` : ''}</span>}
      </span>
    </span>
  );
}

/** A commit's card, read from the repository when it opens: author, date, files and lines. */
export function CommitCard({ row }: { row: CommitRow }) {
  const args = useMemo(() => ({ id: row.hash, diffChars: 1, ...(row.folder ? { folder: row.folder } : {}) }), [row.hash, row.folder]);
  const q = useQuery('ax_history', args, { maxAgeMs: 300_000 });
  const detail = q.result && !q.result.isError ? parseCommitDetail(q.result.structuredContent) : null;
  const added = detail?.files.reduce((n, f) => n + f.added, 0) ?? 0;
  const removed = detail?.files.reduce((n, f) => n + f.removed, 0) ?? 0;
  const merged = row.prs.some((p) => p.state === 'merged');
  return (
    <span className="hcard-body" data-testid="commit-card">
      <span className="hcard-title">{row.subject}</span>
      <span className="hcard-meta">
        <span className="mono">{row.hash.slice(0, 7)}</span>
        {row.repo && <span>{row.repo.url.replace(/^https?:\/\/[^/]+\//, '')}{row.prs[0] ? ` #${row.prs[0].n}` : ''}</span>}
        {merged && <span className="av-state av-state--merged"><Icon name="git-merge" /> merged</span>}
      </span>
      {q.loading && !detail ? <Thinking label="Reading the commit" />
        : detail ? (
          <span className="hcard-meta">
            {detail.author && <span><Icon name="account" /> {detail.author}</span>}
            {detail.atMs !== null && <span>{new Date(detail.atMs).toLocaleString(UI_LOCALE, { dateStyle: 'medium', timeStyle: 'short' })}</span>}
            {detail.files.length > 0 && <span>{plural(detail.files.length, 'file')} changed</span>}
            {detail.files.length > 0 && <span className="av-lines"><span className="av-add">+{added.toLocaleString(UI_LOCALE)}</span> <span className="av-del">−{removed.toLocaleString(UI_LOCALE)}</span></span>}
          </span>
        ) : null}
    </span>
  );
}

/** A pull request as a chip: merged (from a merge commit) or with no state; its card says what ax knows. */
export function PrChip({ pr, commit }: { pr: PrRef; commit: CommitRow | null }) {
  const chip = (
    <span className={`av-pr${pr.state === 'merged' ? ' av-pr--merged' : ''}`} data-testid="pr-chip" data-state={pr.state ?? 'unknown'}>
      <Icon name={pr.state === 'merged' ? 'git-merge' : 'git-pull-request'} />
      {pr.url ? <OutLink href={pr.url} aria-label={`Pull request #${pr.n}${pr.state ? `, ${pr.state}` : ''} (opens in a new tab)`}>#{pr.n}</OutLink> : <span>#{pr.n}</span>}
    </span>
  );
  if (!commit) return chip;
  return <HoverCard label={`Pull request #${pr.n}`} trigger={chip} card={() => <CommitCard row={commit} />} />;
}

function CommitTitle({ row }: { row: CommitRow }) {
  return (
    <span className="av-commit-title">
      <HoverCard label={`Commit ${row.hash.slice(0, 7)}`} trigger={<HashChip hash={row.hash} repo={row.repo} />} card={() => <CommitCard row={row} />} />
      <span className="av-subject"><RefText text={row.subject} repo={row.repo} /></span>
    </span>
  );
}

/** Opens a session on the Sessions page, when the connection shows it. */
type OnSession = ((session: string) => void) | null;

function ChatTitle({ row, onSession }: { row: ChatRow; onSession: OnSession }) {
  // Without a Sessions page the name still takes focus, so its card is reached by keyboard.
  const link = onSession
    ? <SessionLink id={row.session} hint={row.title} max={80} className="av-session" onOpen={() => onSession(row.session)} />
    : <span tabIndex={0} className="av-focus"><SessionLink id={row.session} hint={row.title} max={80} className="av-session" /></span>;
  return <HoverCard label={`Session ${row.title}`} trigger={link} card={() => <SessionCard chat={row} />} />;
}

/** The pull requests of the period, merged ones grouped ("7 merged") and folded. */
function PrSummary({ rows, bare = false }: { rows: readonly PeriodRow[]; /** Inside another row of disclosures: no wrapper of its own. */ bare?: boolean }) {
  const groups = useMemo(() => prGroups(rows), [rows]);
  const commitOf = (n: number) => rows.find((r): r is CommitRow => r.kind === 'commit' && r.prs.some((p) => p.n === n)) ?? null;
  if (groups.merged.length + groups.other.length === 0) return null;
  return (
    <div className={bare ? 'av-prs-inline' : 'av-prs'} data-testid="pr-summary">
      {groups.merged.length > 0 && (
        <details className="av-pr-group">
          <summary><Icon name="git-merge" /> {groups.merged.length} merged</summary>
          <span className="av-pr-list">{groups.merged.map((p) => <PrChip key={p.n} pr={p} commit={commitOf(p.n)} />)}</span>
        </details>
      )}
      {groups.other.length > 0 && (
        <details className="av-pr-group">
          <summary><Icon name="git-pull-request" /> {plural(groups.other.length, 'pull request')}</summary>
          <span className="av-pr-list">{groups.other.map((p) => <PrChip key={p.n} pr={p} commit={commitOf(p.n)} />)}</span>
        </details>
      )}
    </div>
  );
}

/** The period's work as closed disclosures: merged and open pull requests, commits and chats. */
function FoldedRows({ rows, onSession }: { rows: readonly PeriodRow[]; onSession: OnSession }) {
  const commits = rows.filter((r): r is CommitRow => r.kind === 'commit');
  const chats = rows.filter((r): r is ChatRow => r.kind === 'chat');
  return (
    <div className="av av--folded" data-testid="period-view" data-shape="folded">
      <div className="av-prs av-folds">
        <PrSummary rows={rows} bare />
        {commits.length > 0 && (
          <details className="av-pr-group av-fold" data-testid="fold-commits">
            <summary><Icon name="git-commit" /> {plural(commits.length, 'commit')}</summary>
            <ul className="av-list">{commits.map((c) => <CommitItem key={c.id} row={c} />)}</ul>
          </details>
        )}
        {chats.length > 0 && (
          <details className="av-pr-group av-fold" data-testid="fold-chats">
            <summary><Icon name="comment-discussion" /> {plural(chats.length, 'chat')}</summary>
            <ul className="av-list">{chats.map((c) => <Thread key={c.id} row={c} onSession={onSession} />)}</ul>
          </details>
        )}
      </div>
    </div>
  );
}

const COLUMNS: { key: SortKey; label: string }[] = [
  { key: 'when', label: 'When' }, { key: 'what', label: 'What' }, { key: 'kind', label: 'Kind' }, { key: 'folder', label: 'Folder' },
];

function Table({ rows, onSession }: { rows: readonly PeriodRow[]; onSession: OnSession }) {
  const [sort, setSort] = useState<{ key: SortKey; desc: boolean }>({ key: 'when', desc: true });
  const sorted = useMemo(() => sortRows(rows, sort.key, sort.desc), [rows, sort]);
  return (
    <div className="av-table-wrap" tabIndex={0} role="region" aria-label="The period as a table">
      <table className="av-table" data-testid="period-table">
        <thead>
          <tr>
            {COLUMNS.map((c) => (
              <th key={c.key} scope="col" aria-sort={sort.key === c.key ? (sort.desc ? 'descending' : 'ascending') : 'none'}>
                <button type="button" className="av-sort" onClick={() => setSort((s) => ({ key: c.key, desc: s.key === c.key ? !s.desc : c.key === 'when' }))}>
                  {c.label}{sort.key === c.key && <Icon name={sort.desc ? 'arrow-down' : 'arrow-up'} />}
                </button>
              </th>
            ))}
            <th scope="col">Details</th>
          </tr>
        </thead>
        <tbody>
          {sorted.map((r) => (
            <tr key={r.id}>
              <td className="av-when">{when(r)}</td>
              <td>{r.kind === 'commit' ? <span className="av-subject"><RefText text={r.subject} repo={r.repo} /></span> : <ChatTitle row={r} onSession={onSession} />}</td>
              <td><span className="av-kind"><Icon name={r.kind === 'commit' ? 'git-commit' : 'comment-discussion'} /> {r.kind}</span></td>
              <td>{folderName(r.folder)}</td>
              <td>{r.kind === 'commit'
                ? <span className="av-details"><HoverCard label={`Commit ${r.hash.slice(0, 7)}`} trigger={<HashChip hash={r.hash} repo={r.repo} />} card={() => <CommitCard row={r} />} />{r.prs.map((p) => <PrChip key={p.n} pr={p} commit={r} />)}</span>
                : <span className="av-details">{plural(r.turns.length, 'request')}<AgentBadge agent={r.agent} /></span>}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Thread({ row, onSession }: { row: ChatRow; onSession: OnSession }) {
  const shown = row.turns.slice(-3);
  return (
    <li className="av-thread" data-testid="thread-row">
      <span className="av-thread-icon" aria-hidden="true"><Icon name="comment-discussion" /></span>
      <div className="av-thread-main">
        <div className="av-thread-head">
          <ChatTitle row={row} onSession={onSession} />
          <span className="av-thread-meta"><AgentBadge agent={row.agent} />{row.folder && <span><Icon name="folder" /> {folderName(row.folder)}</span>}<time>{when(row)}</time></span>
        </div>
        {row.subtitle && <p className="av-thread-sub">{row.subtitle}</p>}
        {shown.length > 0 && (
          <ul className="av-children" aria-label="Requests">
            {row.turns.length > shown.length && <li className="av-child av-child--more">{plural(row.turns.length - shown.length, 'earlier request')}</li>}
            {shown.map((t) => <li key={t.atMs} className="av-child"><time>{time(t.atMs)}</time> <span>{t.request.replace(/\s+/g, ' ').slice(0, 160)}</span></li>)}
          </ul>
        )}
      </div>
    </li>
  );
}

function CommitItem({ row }: { row: CommitRow }) {
  return (
    <li className="av-thread av-thread--commit" data-testid="commit-row">
      <span className="av-thread-icon" aria-hidden="true"><Icon name="git-commit" /></span>
      <div className="av-thread-main">
        <div className="av-thread-head">
          <CommitTitle row={row} />
          <span className="av-thread-meta">{row.prs.map((p) => <PrChip key={p.n} pr={p} commit={row} />)}{row.folder && <span><Icon name="repo" /> {folderName(row.folder)}</span>}<time>{when(row)}</time></span>
        </div>
      </div>
    </li>
  );
}

const STEP = 15;

/**
 * What ax found for a period, as components: commits as rows (hash to the forge,
 * pull requests as chips), chats as threads with their requests, in the shape the
 * person asked for: a sortable table, a list of threads or a tree per day.
 */
export default function PeriodAnswerView({ days, shape, onSession = null, collapsed = false }: { days: readonly HistoryDay[]; shape: Shape; onSession?: OnSession; /** Only folded counts ("84 commits"), opened on a click: the rows are not the answer. */ collapsed?: boolean }) {
  const rows = useMemo(() => periodRows(days), [days]);
  const [limit, setLimit] = useState(STEP);
  if (rows.length === 0) return null;
  if (collapsed) return <FoldedRows rows={rows} onSession={onSession} />;
  const more = rows.length > limit;
  const shown = rows.slice(0, limit);
  return (
    <div className={`av av--${shape}`} data-testid="period-view" data-shape={shape}>
      <PrSummary rows={rows} />
      {shape === 'table' ? <Table rows={shown} onSession={onSession} />
        : shape === 'tree' ? (
          <ul className="av-tree" data-testid="period-tree">
            {treeOf(shown).map((d) => (
              <li key={d.day} className="av-tree-day">
                <details open>
                  <summary><Icon name="calendar" /> {dayName(d.day)} <span className="av-count">{plural(d.chats.length, 'chat')} · {plural(d.commits.length, 'commit')}</span></summary>
                  <ul className="av-list">
                    {d.chats.map((c) => <Thread key={c.id} row={c} onSession={onSession} />)}
                    {d.commits.length > 0 && (
                      <li className="av-tree-commits">
                        <details>
                          <summary><Icon name="git-commit" /> {plural(d.commits.length, 'commit')}</summary>
                          <ul className="av-list">{d.commits.map((c) => <CommitItem key={c.id} row={c} />)}</ul>
                        </details>
                      </li>
                    )}
                  </ul>
                </details>
              </li>
            ))}
          </ul>
        ) : (
          <ul className="av-list" data-testid="period-list">
            {shown.map((r) => (r.kind === 'chat' ? <Thread key={r.id} row={r} onSession={onSession} /> : <CommitItem key={r.id} row={r} />))}
          </ul>
        )}
      {more && <button type="button" className="btn btn-subtle btn-sm av-more" onClick={() => setLimit((l) => l + rows.length)}>Show all {rows.length.toLocaleString(UI_LOCALE)}</button>}
    </div>
  );
}

/**
 * Another period than the chat's own, in a shape ("toon dat van vandaag in een tabel"):
 * ax reads that period's chats and commits, then lays them out like the chat's own.
 */
export function PeriodReadView({ since, until, filters, shape, onSession = null }: { since: string | null; until: string | null; filters: Record<string, string>; shape: Shape; onSession?: OnSession }) {
  const now = new Date();
  const today = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-${String(now.getDate()).padStart(2, '0')}`;
  const args = useMemo(() => ({ since: since ?? '2000-01-01', until: until ?? today, limit: 200, format: 'json', ...filters }), [since, until, today, JSON.stringify(filters)]); // eslint-disable-line react-hooks/exhaustive-deps
  const q = useQuery('ax_history', args, { maxAgeMs: 30_000 });
  const parsed = q.result && !q.result.isError ? parseHistory(q.result.structuredContent) : null;
  if (q.loading && !parsed) return <Thinking label="Reading the period" />;
  if (parsed?.kind !== 'overview') return <p className="hint">The history of that period could not be read.</p>;
  return <PeriodAnswerView days={parsed.days} shape={shape} onSession={onSession} />;
}
