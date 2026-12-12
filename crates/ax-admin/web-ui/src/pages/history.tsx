import { useMemo, useState, type FormEvent } from 'react';
import { useActiveConnection } from '../activeConnection';
import { callTool } from '../api';
import Badge from '../components/Badge';
import {
  dayOf, EMPTY_WINDOWS_TO_STOP, namesPeriod, filterArgs, folderName, parseHistory, parseRecall, periodArgs, periodEnd, periodStart, PERIODS, windowOf,
  type HistoryAnswer, type HistoryDay, type Period,
} from '../historyModel';
import { ago } from '../memoryModel';
import { useEffect } from 'react';
import { useNavigation, usePersistentState, useQuery } from '../store/hooks';
import { Growing, ScrollEnd, useGrowing, useMorePages } from '../ui/InfiniteScroll';
import Icon from '../ui/Icon';
import Thinking from '../ui/Thinking';
import Typewriter from '../ui/Typewriter';
import { composeAnswer } from '../historyAnswer';
import { fallbackReaction } from '../answerModel';
import { ModelText, useModelReply } from '../components/ModelAnswer';
import { PageCard, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';
import { HistoryImportBlade } from './historyImport';
import '../styles/pages/history.css';

const PERIOD_LABEL: Readonly<Record<Period, string>> = {
  all: 'All time', today: 'Today', yesterday: 'Yesterday', 'this week': 'This week', 'last week': 'Last week',
  'last 30 days': 'Last 30 days', 'this month': 'This month', 'last month': 'Last month', custom: 'Dates',
};

const weekday = (day: string) => new Date(`${day}T12:00:00`).toLocaleDateString(undefined, { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' });
const time = (ms: number) => new Date(ms).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' });

interface Filters { agent: string; folder: string; commit: string; session: string }
const NO_FILTERS: Filters = { agent: '', folder: '', commit: '', session: '' };

/** Every call asks for JSON as text, so an answer the server keeps in its context cache reads back as data. */
const AS_JSON = { format: 'json' } as const;

/** The answer, or why it could not be read: never the raw text of a cached answer. */
function readHistory(result: { isError: boolean; text: string; structuredContent: unknown } | null): HistoryAnswer | null {
  if (!result || result.isError) return null;
  return parseHistory(result.structuredContent);
}

/**
 * What was done when, in one search box: a question in plain words ("wat heb ik
 * gisteren gedaan?"), a topic, file, symbol or commit, searched in all history:
 * chats, turns, commits and memories, by their words and, with a model on, by
 * meaning. A period in the question is understood; the period buttons narrow it.
 * Empty, the page lists every chat and commit day by day.
 */
export function HistoryPage() {
  const [period, setPeriod] = usePersistentState<Period>('history:period', 'all');
  const [from, setFrom] = usePersistentState('history:from', '');
  const [to, setTo] = usePersistentState('history:to', '');
  const [draft, setDraft] = useState('');
  const [text, setText] = useState('');
  const [filterDraft, setFilterDraft] = useState<Filters>(NO_FILTERS);
  const [filtersApplied, setFiltersApplied] = useState<Filters>(NO_FILTERS);
  const now = useMemo(() => Date.now(), [period, from, to, text, filtersApplied]); // eslint-disable-line react-hooks/exhaustive-deps
  const start = periodStart(period, now, from);
  const end = periodEnd(period, now, to);
  const filters = useMemo(() => filterArgs(filtersApplied), [filtersApplied]);
  const filtered = Object.keys(filters).length > 0;

  // Search sends a question here as the page item: it is asked at once.
  const nav = useNavigation();
  useEffect(() => {
    if (nav.active && nav.item) { setDraft(nav.item); setText(nav.item); }
  }, [nav.active, nav.item]);

  const submit = (e: FormEvent) => { e.preventDefault(); setText(draft.trim()); setFiltersApplied(filterDraft); };
  const clear = () => { setDraft(''); setText(''); setFilterDraft(NO_FILTERS); setFiltersApplied(NO_FILTERS); };
  const [importing, setImporting] = useState(false);

  return (
    <PageShell className="history-page">
      <PageHero eyebrow="Persistent Memory" title="History" subtitle="Search everything you and your agents did: chats, requests, answers, commits and memories. Ask in your own words; a period in the question is understood." actions={<button type="button" className="btn btn-sm" onClick={() => setImporting(true)}>Import claude.ai chats</button>} />
      {importing && <HistoryImportBlade onClose={() => setImporting(false)} />}
      <PageCard>
        <form className="history-filters" onSubmit={submit} role="search" data-testid="history-filters">
          <div className="history-ask">
            <div className="search-field search-field--grow">
              <Icon name="search" />
              <input type="search" className="search-input" aria-label="Search all history" placeholder="Ask or search: “wat heb ik gisteren gedaan?”, a topic, file, symbol or commit" value={draft} onChange={(e) => setDraft(e.target.value)} />
            </div>
            <button type="submit" className="btn btn-sm">Search</button>
            {(text || filtered) && <button type="button" className="btn btn-subtle btn-sm" onClick={clear}>Clear</button>}
          </div>
          <div className="history-periods" role="radiogroup" aria-label="Period">
            {PERIODS.map((p) => (
              <button key={p} type="button" role="radio" aria-checked={period === p} className="segmented-item" onClick={() => setPeriod(p)}>{PERIOD_LABEL[p]}</button>
            ))}
            <span className="hint">{period === 'all' ? (text ? 'All history' : 'All history, newest first') : start === end ? weekday(start) : `${weekday(start)} – ${weekday(end)}`}</span>
          </div>
          {period === 'custom' && (
            <div className="history-dates">
              <label>From <input type="date" value={from} onChange={(e) => setFrom(e.target.value)} /></label>
              <label>To <input type="date" value={to} onChange={(e) => setTo(e.target.value)} /></label>
            </div>
          )}
          <details className="history-more-filters" open={filtered}>
            <summary>Filters{filtered ? ` (${Object.keys(filters).length})` : ''}</summary>
            <div className="history-more">
              <input aria-label="Agent" placeholder="Agent: claude, copilot, cursor" value={filterDraft.agent} onChange={(e) => setFilterDraft({ ...filterDraft, agent: e.target.value })} />
              <input aria-label="Folder or project" placeholder="Folder or project" value={filterDraft.folder} onChange={(e) => setFilterDraft({ ...filterDraft, folder: e.target.value })} />
              <input aria-label="Commit" placeholder="Commit hash or subject" value={filterDraft.commit} onChange={(e) => setFilterDraft({ ...filterDraft, commit: e.target.value })} />
              <input aria-label="Session" placeholder="Session or chat id" value={filterDraft.session} onChange={(e) => setFilterDraft({ ...filterDraft, session: e.target.value })} />
            </div>
          </details>
        </form>
      </PageCard>
      {text
        ? <Answer text={text} period={period} start={start} end={end} filters={filters} />
        : <PeriodDays period={period} start={start} end={end} filters={filters} />}
    </PageShell>
  );
}

/** Every chat and commit of the period, newest day first; older weeks load while scrolling. */
function PeriodDays({ period, start, end, filters }: { period: Period; start: string; end: string; filters: Record<string, string> }) {
  const connection = useActiveConnection();
  const first = windowOf(start, end);
  const args = useMemo(() => ({ since: first.since, until: first.until, limit: 2000, ...AS_JSON, ...filters }), [first.since, first.until, filters]);
  const query = useQuery('ax_history', args, { maxAgeMs: 30_000 });
  const answer = readHistory(query.result);
  const key = `${period}|${start}|${end}|${JSON.stringify(filters)}`;
  const older = useMorePages<HistoryDay, string>(key, first.next, async (cursor) => {
    // "All time" skips empty weeks, and stops after a long stretch of them.
    let at: string | null = cursor;
    for (let empty = 0; at && empty < EMPTY_WINDOWS_TO_STOP; empty++) {
      const w = windowOf(start, at);
      const result = await callTool(connection.id, 'ax_history', { since: w.since, until: w.until, limit: 2000, ...AS_JSON, ...filters });
      const page = readHistory(result);
      if (!page || page.kind !== 'overview') throw new Error(result.isError ? result.text.split('\n')[0] || 'The environment refused the call' : 'This part of the history could not be read.');
      if (page.days.length > 0 || period !== 'all') return { rows: page.days, next: w.next };
      at = w.next;
    }
    return { rows: [], next: null };
  });
  const days = answer?.kind === 'overview' ? [...answer.days, ...older.rows] : older.rows;
  const grow = useGrowing(days, 'days', 7);
  if (query.loading) return <PageCard><Skeleton lines={6} /></PageCard>;
  if (query.error || (query.result && !answer)) return <PageCard><PageEmpty title="The history could not be read">{query.error ? query.error.split('\n')[0] : 'The answer was not in the expected form.'} <button type="button" className="btn btn-subtle btn-sm" onClick={() => void query.refetch()}>Try again</button></PageEmpty></PageCard>;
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

/**
 * The answer to a question or search, from all history (or the chosen period):
 * the days a period in the question names, or the turns, commits and chats that
 * hold its words, and the memories found by words or meaning.
 */
function Answer({ text, period, start, end, filters }: { text: string; period: Period; start: string; end: string; filters: Record<string, string> }) {
  // A period in the question ("gisteren") wins over the period buttons.
  const bounds = namesPeriod(text) ? {} : periodArgs(period, start, end);
  const historyArgs = useMemo(() => ({ query: text, limit: 50, ...AS_JSON, ...bounds, ...filters }), [text, JSON.stringify(bounds), filters]); // eslint-disable-line react-hooks/exhaustive-deps
  const recallArgs = useMemo(() => ({ query: text, limit: 20, ...bounds }), [text, JSON.stringify(bounds)]); // eslint-disable-line react-hooks/exhaustive-deps
  const history = useQuery('ax_history', historyArgs, { maxAgeMs: 30_000 });
  const recall = useQuery('ax_recall', recallArgs, { maxAgeMs: 30_000 });
  const answer = readHistory(history.result);
  const memories = recall.result && !recall.result.isError ? parseRecall(recall.result.structuredContent) : [];
  const entries = answer?.kind === 'search' ? answer.entries : [];
  const chats = answer?.kind === 'search' ? answer.chats : [];
  const days = answer?.kind === 'overview' ? answer.days : [];
  const growDays = useGrowing(days, 'days', 7);
  const growEntries = useGrowing(entries, 'turns and commits');
  const growChats = useGrowing(chats, 'chats');
  const growMemories = useGrowing(memories, 'memories');
  const waiting = history.loading || recall.loading;
  const written = useMemo(() => (waiting ? [] : composeAnswer(text, answer, memories)), [waiting, text, answer, memories]);
  // With an answer model on, it writes the answer from what was found; without, the page puts one together.
  const found = !waiting && !history.error && answer !== null;
  const model = useModelReply(text, found, history.result?.structuredContent, recall.result && !recall.result.isError ? recall.result.structuredContent : null);
  const byModel = model.phase === 'thinking' || model.phase === 'streaming' || model.phase === 'done';
  const reaction = waiting || model.phase === 'checking' ? null
    : byModel ? model.reaction
      : fallbackReaction(answer, memories);
  return (
    <div className="history-days" data-testid="history-answer">
      <PageCard className="history-reply" title="Answer" {...(byModel ? { description: `Written by ax's local model${model.tokensPerSec > 0 ? ` · ${Math.round(model.tokensPerSec)} tokens/s` : ''}` } : {})}>
        <div className="card-body">
          <div className="history-question" data-testid="history-question">
            <Icon name="account" />
            <p>{text}</p>
            {reaction && <span className="reaction-bubble" role="img" aria-label={`Reaction: ${reaction}`} data-testid="history-reaction" key={reaction}>{reaction}</span>}
          </div>
          {waiting || model.phase === 'checking' ? <Thinking />
            : byModel ? <div data-testid="history-reply"><ModelText reply={model} /></div>
              : <div data-testid="history-reply"><Typewriter paragraphs={written} /></div>}
        </div>
      </PageCard>
      {waiting ? null
        : history.error || !answer ? <PageCard><PageEmpty title="The history could not be read">{history.error ? history.error.split('\n')[0] : 'The answer was not in the expected form.'} <button type="button" className="btn btn-subtle btn-sm" onClick={() => void history.refetch()}>Try again</button></PageEmpty></PageCard>
        : answer.kind === 'overview' ? (
          <>
            {growDays.grown.map((d) => <DayCard key={d.day} day={d} />)}
            {growDays.end}
          </>
        ) : (
          <>
            {entries.length > 0 && <PageCard title="Turns and commits" description="Agent turns that worked on it and the commits that changed it, newest first.">
              {(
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
            </PageCard>}
            {chats.length > 0 && <PageCard title="Chats" description="Requests and answers in any folder that hold these words.">
              {(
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
            </PageCard>}
          </>
        )}
      {!waiting && (memories.length > 0 || recall.error) && <PageCard title="Memories" description="Decisions, fixes, lessons and agent turns that match, by their words and, with semantic search on, by meaning.">
        {recall.error ? <PageEmpty title="The memories could not be searched">{recall.error.split('\n')[0]}</PageEmpty> : (
          <ul className="history-hits" data-testid="history-memories">
            {growMemories.grown.map((m) => (
              <li key={m.id}>
                <Icon name={m.kind === 'turn' ? 'comment' : 'lightbulb'} />
                <time title={m.createdAt ? new Date(m.createdAt).toLocaleString() : ''}>{m.createdAt ? ago(m.createdAt) : ''}</time>
                <div>
                  <p className="history-request">{m.title}</p>
                  {m.excerpt && m.excerpt !== m.title && <p className="history-answer">{m.excerpt}</p>}
                  <p className="hint">{m.kind}{m.byMeaning ? ' · found by meaning' : ''}</p>
                </div>
              </li>
            ))}
          </ul>
        )}
        {growMemories.end}
      </PageCard>}
    </div>
  );
}
