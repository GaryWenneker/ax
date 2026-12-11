import { useMemo, useState, type FormEvent } from 'react';
import { useActiveConnection } from '../activeConnection';
import { callTool } from '../api';
import Badge from '../components/Badge';
import Code from '../components/Code';
import { dayOf, filterArgs, folderName, parseHistory, periodEnd, periodStart, PERIODS, windowOf, type HistoryDay, type Period } from '../historyModel';
import { ago } from '../memoryModel';
import { usePersistentState, useQuery } from '../store/hooks';
import { Growing, ScrollEnd, useGrowing, useMorePages } from '../ui/InfiniteScroll';
import Icon from '../ui/Icon';
import { PageCard, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';
import '../styles/pages/history.css';

const PERIOD_LABEL: Readonly<Record<Period, string>> = {
  today: 'Today', yesterday: 'Yesterday', 'this week': 'This week', 'last week': 'Last week',
  'last 30 days': 'Last 30 days', 'this month': 'This month', 'last month': 'Last month', custom: 'Dates',
};

const weekday = (day: string) => new Date(`${day}T12:00:00`).toLocaleDateString(undefined, { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' });
const time = (ms: number) => new Date(ms).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' });

interface Filters { query: string; agent: string; folder: string; commit: string; session: string; words: string }
const EMPTY: Filters = { query: '', agent: '', folder: '', commit: '', session: '', words: '' };

/**
 * What was done when: every chat and commit of a period, day by day, and the turns,
 * commits and chats about a topic. The same questions as `ax history` and `ax_history`,
 * with the same filters: agent, folder or project, commit, session, and a period in
 * words ("vorige week", "last 3 days") or dates.
 */
export function HistoryPage() {
  const [period, setPeriod] = usePersistentState<Period>('history:period', 'last week');
  const [from, setFrom] = usePersistentState('history:from', '');
  const [to, setTo] = usePersistentState('history:to', '');
  const [draft, setDraft] = useState<Filters>(EMPTY);
  const [applied, setApplied] = useState<Filters>(EMPTY);
  const now = useMemo(() => Date.now(), [period, from, to, applied]); // eslint-disable-line react-hooks/exhaustive-deps
  const start = periodStart(period, now, from);
  const end = periodEnd(period, now, to);
  const filters = filterArgs(applied);
  const searching = applied.query.trim() !== '';

  const submit = (e: FormEvent) => { e.preventDefault(); setApplied(draft); };
  const clear = () => { setDraft(EMPTY); setApplied(EMPTY); };

  return (
    <PageShell className="history-page">
      <PageHero eyebrow="Persistent Memory" title="History" subtitle="What you and your agents did, day by day: chats, requests, answers and commits. Ask by period, topic, file, symbol, agent, folder, commit or session." />
      <PageCard>
        <form className="history-filters" onSubmit={submit} role="search" data-testid="history-filters">
          <div className="history-periods" role="radiogroup" aria-label="Period">
            {PERIODS.map((p) => (
              <button key={p} type="button" role="radio" aria-checked={period === p} className="segmented-item" onClick={() => setPeriod(p)}>{PERIOD_LABEL[p]}</button>
            ))}
          </div>
          {period === 'custom' && (
            <div className="history-dates">
              <label>From <input type="date" value={from} onChange={(e) => setFrom(e.target.value)} /></label>
              <label>To <input type="date" value={to} onChange={(e) => setTo(e.target.value)} /></label>
            </div>
          )}
          <div className="search-field search-field--grow">
            <Icon name="search" />
            <input type="search" className="search-input" aria-label="Topic, file or symbol" placeholder="Topic, file or symbol (empty: everything in the period)" value={draft.query} onChange={(e) => setDraft({ ...draft, query: e.target.value })} />
          </div>
          <div className="history-more">
            <input aria-label="Agent" placeholder="Agent: claude, copilot, cursor" value={draft.agent} onChange={(e) => setDraft({ ...draft, agent: e.target.value })} />
            <input aria-label="Folder or project" placeholder="Folder or project" value={draft.folder} onChange={(e) => setDraft({ ...draft, folder: e.target.value })} />
            <input aria-label="Commit" placeholder="Commit hash or subject" value={draft.commit} onChange={(e) => setDraft({ ...draft, commit: e.target.value })} />
            <input aria-label="Session" placeholder="Session or chat id" value={draft.session} onChange={(e) => setDraft({ ...draft, session: e.target.value })} />
          </div>
          <div className="history-actions">
            <button type="submit" className="btn btn-sm">Show</button>
            {JSON.stringify(applied) !== JSON.stringify(EMPTY) && <button type="button" className="btn btn-subtle btn-sm" onClick={clear}>Clear filters</button>}
            <span className="hint">{start === end ? weekday(start) : `${weekday(start)} – ${weekday(end)}`}</span>
          </div>
        </form>
      </PageCard>
      {searching
        ? <TopicResults query={applied.query} since={start} until={end} filters={filters} />
        : <PeriodDays start={start} end={end} filters={filters} />}
      <RecallInPeriod since={start} until={end} />
    </PageShell>
  );
}

/** Every chat and commit of the period, newest day first; older weeks load while scrolling. */
function PeriodDays({ start, end, filters }: { start: string; end: string; filters: Record<string, string> }) {
  const connection = useActiveConnection();
  const first = windowOf(start, end);
  const args = useMemo(() => ({ since: first.since, until: first.until, limit: 2000, ...filters }), [first.since, first.until, filters]); // eslint-disable-line react-hooks/exhaustive-deps
  const query = useQuery('ax_history', args, { maxAgeMs: 30_000 });
  const answer = parseHistory(query.result?.structuredContent);
  const key = `${start}|${end}|${JSON.stringify(filters)}`;
  const older = useMorePages<HistoryDay, string>(key, first.next, async (cursor) => {
    const w = windowOf(start, cursor);
    const result = await callTool(connection.id, 'ax_history', { since: w.since, until: w.until, limit: 2000, ...filters });
    const page = result.isError ? null : parseHistory(result.structuredContent);
    if (!page || page.kind !== 'overview') throw new Error(result.text || 'The environment refused the call');
    return { rows: page.days, next: w.next };
  });
  const days = answer?.kind === 'overview' ? [...answer.days, ...older.rows] : older.rows;
  const grow = useGrowing(days, 'days', 7);
  if (query.loading) return <PageCard><Skeleton lines={6} /></PageCard>;
  if (query.error) return <PageCard><PageEmpty title="The history could not be read">{query.error}</PageEmpty></PageCard>;
  return (
    <div className="history-days" data-testid="history-days">
      {days.length === 0 && !older.more && <PageCard><PageEmpty title="Nothing in this period">No chat or commit matches. Only chats that ax recorded or imported are kept.</PageEmpty></PageCard>}
      {grow.grown.map((d) => <DayCard key={d.day} day={d} />)}
      {grow.more ? grow.end : <ScrollEnd what="days" more={older.more} loading={older.loading} error={older.error} onMore={older.loadMore} />}
    </div>
  );
}

function DayCard({ day }: { day: HistoryDay }) {
  return (
    <PageCard className="history-day" title={weekday(day.day)} description={`${day.requests} request(s) in ${day.chats.length} chat(s), ${day.commits.length} commit(s)`}>
      {day.chats.map((chat) => (
        <details key={`${chat.project}|${chat.session}`} className="history-chat" open={day.chats.length <= 3}>
          <summary>
            <Icon name="comment-discussion" />
            <span className="history-chat-title">{chat.title || chat.turns[chat.turns.length - 1]?.request || chat.session}</span>
            {chat.agent && <Badge icon="hubot" label={chat.agent} tone="info" />}
            <span className="hint" title={chat.sourceDir ?? chat.project}>{folderName(chat.sourceDir ?? chat.project)}</span>
            <span className="hint">{chat.turns.length} request(s)</span>
          </summary>
          <Growing items={chat.turns} what="requests" step={20}>{(grown) => (
          <ol className="history-turns">
            {grown.map((t) => (
              <li key={t.turn || t.atMs}>
                <time>{time(t.atMs)}</time>
                <div>
                  <p className="history-request">{t.request}</p>
                  {t.answer && <p className="history-answer">{t.answer}</p>}
                </div>
              </li>
            ))}
          </ol>
          )}</Growing>
          <p className="hint history-session">Session {chat.session}</p>
        </details>
      ))}
      {day.commits.length > 0 && (
        <Growing items={day.commits} what="commits" step={25}>{(grown) => (
        <ul className="history-commits">
          {grown.map((c) => (
            <li key={`${c.hash}|${c.folder ?? ''}`}>
              <Icon name="git-commit" />
              <time>{time(c.atMs)}</time>
              <code>{c.hash}</code>
              <span>{c.subject}</span>
              {c.folder && <span className="hint">{folderName(c.folder)}</span>}
            </li>
          ))}
        </ul>
        )}</Growing>
      )}
    </PageCard>
  );
}

/** The turns, commits and chats about a topic in the period. */
function TopicResults({ query: topic, since, until, filters }: { query: string; since: string; until: string; filters: Record<string, string> }) {
  const args = useMemo(() => ({ query: topic, since, until, limit: 50, ...filters }), [topic, since, until, filters]);
  const query = useQuery('ax_history', args, { maxAgeMs: 30_000 });
  const answer = parseHistory(query.result?.structuredContent);
  const entries = answer?.kind === 'search' ? answer.entries : [];
  const chats = answer?.kind === 'search' ? answer.chats : [];
  const growEntries = useGrowing(entries, 'turns and commits');
  const growChats = useGrowing(chats, 'chats');
  if (query.loading) return <PageCard><Skeleton lines={6} /></PageCard>;
  if (query.error) return <PageCard><PageEmpty title="The history could not be read">{query.error}</PageEmpty></PageCard>;
  return (
    <>
      <PageCard title={`Turns and commits about “${topic}”`} description="Agent turns of this project that touched it, and the commits that changed it.">
        {entries.length === 0 ? <PageEmpty title="No turn or commit matches" /> : (
          <ul className="history-hits" data-testid="history-entries">
            {growEntries.grown.map((e) => (
              <li key={`${e.kind}|${e.id}`}>
                <Icon name={e.kind === 'commit' ? 'git-commit' : 'comment'} />
                <time title={new Date(e.atMs).toLocaleString()}>{dayOf(e.atMs)} {time(e.atMs)}</time>
                <div>
                  <p className="history-request">{e.title}</p>
                  {e.outcome && <p className="history-answer">{e.outcome}</p>}
                  {e.files.length > 0 && <p className="hint">{e.files.slice(0, 6).join(', ')}</p>}
                </div>
              </li>
            ))}
          </ul>
        )}
        {growEntries.end}
      </PageCard>
      <PageCard title="Chats about it" description="Requests and answers in any folder that hold the topic's words.">
        {chats.length === 0 ? <PageEmpty title="No chat matches" /> : (
          <ul className="history-hits" data-testid="history-chats">
            {growChats.grown.map((c, i) => (
              <li key={`${c.session}|${c.atMs}|${i}`}>
                <Icon name="comment-discussion" />
                <time title={new Date(c.atMs).toLocaleString()}>{ago(c.atMs)}</time>
                <div>
                  <p className="history-request">{c.snippet}</p>
                  <p className="hint">{c.kind} · {folderName(c.project)} · session {c.session}</p>
                </div>
              </li>
            ))}
          </ul>
        )}
        {growChats.end}
      </PageCard>
    </>
  );
}

/** Memories stored in the period: decisions, fixes and lessons, by words or meaning. */
function RecallInPeriod({ since, until }: { since: string; until: string }) {
  const [draft, setDraft] = useState('');
  const [words, setWords] = useState('');
  const args = useMemo(() => (words ? { query: words, since, until, limit: 20 } : null), [words, since, until]);
  const query = useQuery('ax_recall', args, { maxAgeMs: 30_000 });
  return (
    <PageCard title="Memories from this period" description="Search the decisions, fixes and lessons stored in the period. With an admitted model, a question finds memories by meaning too.">
      <form className="filter-row" role="search" onSubmit={(e) => { e.preventDefault(); setWords(draft.trim()); }}>
        <div className="search-field search-field--grow">
          <Icon name="search" />
          <input type="search" className="search-input" aria-label="Search memories in the period" placeholder="What are you looking for?" value={draft} onChange={(e) => setDraft(e.target.value)} />
        </div>
        <button type="submit" className="btn btn-sm">Search</button>
      </form>
      {words && (query.loading ? <Skeleton lines={3} /> : query.error ? <PageEmpty title="Recall failed">{query.error}</PageEmpty> : (
        <Code className="history-recall" data-testid="history-recall" language="markdown" text={query.result?.text ?? ''} />
      ))}
    </PageCard>
  );
}
