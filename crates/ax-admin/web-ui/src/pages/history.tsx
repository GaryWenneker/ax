import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent, type ReactNode } from 'react';
import { useActiveConnection } from '../activeConnection';
import { callTool } from '../api';
import { ideOpenLink } from '../openLinkModel';
import Badge from '../components/Badge';
import ChangedFileTree from '../components/ChangedFileTree';
import SessionLink from '../components/SessionLink';
import { splitChatMemories } from '../chatMemoryModel';
import { cleanMarkupTitle } from '../taggedTextModel';
import {
  burstRepos, commitsAfterChat, turnHeadline, dayOf, namesPeriod, filterArgs, folderName, looksClipped, parseHistory, parseRecall, periodArgs, periodEnd, periodStart, PERIODS, relativeDay, timelineOf, windowAt, windowCount, windowOf,
  type HistoryAnswer, type HistoryChat, type HistoryCommit, type HistoryDay, type HistoryTurn, type Period, type TimelineItem,
} from '../historyModel';
import { ago, sessionDetailFrom } from '../memoryModel';
import type { PageId } from '../pages';
import { useNavigation, usePersistentState, useQuery } from '../store/hooks';
import { VirtualItems } from '../ui/VirtualList';
import Icon from '../ui/Icon';
import { PlaceholderBar, scrollParentOf, useRangeSource, useVirtualItems, useVirtualWindow, virtualAttrs } from '../ui/VirtualList';
import { rangeOf } from '../virtualModel';
import Thinking from '../ui/Thinking';
import Typewriter from '../ui/Typewriter';
import { composeAnswer, languageOf } from '../historyAnswer';
import { answerIntro, answerItems, evidenceForModel, evidenceText, gatherEvidence, rankChats, rankMemories, remoteOf, searchTerms, topicOf, type Evidence, type Topic } from '../historyEvidence';
import { isFileQuestion } from '../historyFiles';
import { isAskAxQuestion, withPrevious } from '../askAx';
import { maybeSystemQuestion, parseRetrieval, parseSystem } from '../historyRetrieval';
import RetrievalNote from '../components/RetrievalNote';
import Markdown from '../components/Markdown';
import AskAxAnswer from '../components/AskAxAnswer';
import { isTimeQuestion, periodWords, questionBounds } from '../historyTime';
import { findRefs, remoteToWeb } from '../refLinks';
import { correctionAnswer, layoutAnswer, layoutAsk } from '../followUp';
import { groupsAnswer, groupsTable } from '../featureGroups';
import { periodRows, shapeAsk, type Shape } from '../answerViews';
import PeriodAnswerView, { PeriodReadView } from '../components/answer/PeriodAnswerView';
import { isTopicFollowUp, onlyLayoutWords, periodFollowUp } from '../periodFollowUp';
import { scopeArgs, type Scope, type ScopeCatalog } from '../components/chat/scopeModel';
import { CodeAnswerView, PeriodFilesAnswer } from '../components/answer/FilesAnswerView';
import { fileAsk } from '../fileAnswers';
import { HashChip, RefChips, RefText } from '../components/CommitView';
import { GroundedAnswer, SourceBlade, TimeSpentAnswer, useEvidence, type Open } from '../components/GroundedAnswer';
import '../styles/answer.css';
import { fallbackReaction, startArgs } from '../answerModel';
import AnswerChat, { Folded } from '../components/chat/AnswerChat';
import type { ChatMessage, ChatPeriod, ContextTurn } from '../components/chat/chatModel';
import { checkAnswer } from '../groundedAnswer';
import { PageCard, PageEmpty, PageHero, PageShell } from '../ui/Layout';
import { useSessionLinks, type SessionLinks } from '../useSessionLinks';
import { HistoryImportBlade } from './historyImport';
import '../styles/pages/history.css';
import { UI_LOCALE } from '../locale.ts';

const PERIOD_LABEL: Readonly<Record<Period, string>> = {
  all: 'All time', today: 'Today', yesterday: 'Yesterday', 'this week': 'This week', 'last week': 'Last week',
  'last 30 days': 'Last 30 days', 'this month': 'This month', 'last month': 'Last month', custom: 'Dates',
};

const weekday = (day: string) => new Date(`${day}T12:00:00`).toLocaleDateString(UI_LOCALE, { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' });
const time = (ms: number) => new Date(ms).toLocaleTimeString(UI_LOCALE, { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' });
const plural = (n: number, one: string, many = `${one}s`) => `${n.toLocaleString(UI_LOCALE)} ${n === 1 ? one : many}`;

interface Filters { agent: string; folder: string; commit: string; session: string }
const NO_FILTERS: Filters = { agent: '', folder: '', commit: '', session: '' };

/** Every call asks for JSON as text, so an answer the server keeps in its context cache reads back as data. */
const AS_JSON = { format: 'json' } as const;

/** The scopes chosen in History's chat composer, kept for this tab with the question they belong to. */
const SCOPES_KEY = 'ax-admin:history-chat-scopes';
function storedScopes(question: string): Scope[] {
  try {
    const v = JSON.parse(window.sessionStorage.getItem(SCOPES_KEY) ?? 'null') as { key: string; scopes: Scope[] } | null;
    return v?.key === question ? v.scopes : [];
  } catch {
    return [];
  }
}

/** Agents, folders and sessions of the last 30 days for the scope picker: read once, when it first opens. */
let scopeLists: Promise<Pick<ScopeCatalog, 'agents' | 'folders' | 'sessions'>> | null = null;
function loadScopeLists(connection: string): Promise<Pick<ScopeCatalog, 'agents' | 'folders' | 'sessions'>> {
  scopeLists ??= (async () => {
    const since = new Date(Date.now() - 30 * 86_400_000).toISOString().slice(0, 10);
    const r = await callTool(connection, 'ax_history', { query: '', limit: 300, since, ...AS_JSON }).catch(() => null);
    const a = r && !r.isError ? parseHistory(r.structuredContent) : null;
    const chats = a?.kind === 'overview' ? a.days.flatMap((d) => d.chats) : [];
    const agents = [...new Set(chats.map((c) => c.agent).filter((x): x is string => !!x))].sort();
    const folders = [...new Set(chats.map((c) => c.sourceDir ?? c.project).filter((x): x is string => !!x))].sort();
    const seen = new Set<string>();
    const sessions = chats.filter((c) => (seen.has(c.session) ? false : (seen.add(c.session), true))).slice(0, 60).map((c) => ({ id: c.session, title: c.title || c.session }));
    return { agents, folders, sessions };
  })();
  return scopeLists;
}

/** The answer, or why it could not be read: never the raw text of a cached answer. */
function readHistory(result: { isError: boolean; text: string; structuredContent: unknown } | null): HistoryAnswer | null {
  if (!result || result.isError) return null;
  return parseHistory(result.structuredContent);
}

/**
 * What was done when, in one search box: a question in plain words ("what did I
 * do yesterday?", also in Dutch), a topic, file, symbol or commit, searched in all
 * history: chats, turns, commits and memories, by their words and, with a model
 * on, by meaning. A period in the question is understood; the period buttons
 * narrow it. Empty, the page shows every chat and commit on a timeline per day.
 */
export function HistoryPage({ pages = [] }: { pages?: readonly PageId[] }) {
  const [period, setPeriod] = usePersistentState<Period>('history:period', 'all');
  const [from, setFrom] = usePersistentState('history:from', '');
  const [to, setTo] = usePersistentState('history:to', '');
  const [draft, setDraft] = useState('');
  const [text, setText] = useState('');
  const [filterDraft, setFilterDraft] = useState<Filters>(NO_FILTERS);
  const [filtersApplied, setFiltersApplied] = useState<Filters>(NO_FILTERS);
  // A page left open past midnight moves its period on with the date (a live update renders it again).
  const today = new Date().toDateString();
  const now = useMemo(() => Date.now(), [period, from, to, text, filtersApplied, today]); // eslint-disable-line react-hooks/exhaustive-deps
  const start = periodStart(period, now, from);
  const end = periodEnd(period, now, to);
  const filters = useMemo(() => filterArgs(filtersApplied), [filtersApplied]);
  const filtered = Object.keys(filters).length > 0;
  const links = useSessionLinks(pages, { titles: false });

  // Search sends a question here as the page item: it is asked at once.
  const nav = useNavigation();
  // A period the question names moves the period chips too: chips, composer and note agree.
  // A period chip set by hand since the last question: only then it narrows the next question.
  // A question that names no period is otherwise asked over all time (the chip follows).
  const [periodByHand, setPeriodByHand] = useState(false);
  const pickPeriod = (p: Period) => { setPeriod(p); setPeriodByHand(true); };
  // The question asked before this one: a follow-up without a topic of its own refines it.
  const [previous, setPrevious] = useState('');
  const followPeriod = (q: string) => {
    const b = questionBounds(q, Date.now());
    if (!b) { if (!periodByHand) setPeriod('all'); setPeriodByHand(false); return; }
    setPeriodByHand(false);
    if (b.period === 'custom') { setPeriod('custom'); setFrom(b.since ?? ''); setTo(b.until ?? ''); } else setPeriod(b.period);
  };
  const ask = (q: string) => { if (q && q !== text) setPrevious(text); setText(q); followPeriod(q); };
  useEffect(() => {
    if (nav.active && nav.item) { setDraft(nav.item); ask(nav.item); }
  }, [nav.active, nav.item]); // eslint-disable-line react-hooks/exhaustive-deps

  // The search bar folds away to one line, so the chat sits at the top; remembered.
  const [folded, setFolded] = usePersistentState('history:bar-folded', false);
  const submit = (e: FormEvent) => { e.preventDefault(); ask(draft.trim()); setFiltersApplied(filterDraft); };
  const clear = () => { setDraft(''); setText(''); setFilterDraft(NO_FILTERS); setFiltersApplied(NO_FILTERS); };
  const [importing, setImporting] = useState(false);
  const range = period === 'all' ? (text ? 'All history' : 'All history, newest first') : start === end ? weekday(start) : `${weekday(start)} – ${weekday(end)}`;

  return (
    <PageShell className="history-page">
      <PageHero eyebrow="Persistent Memory" title="History" {...(folded ? {} : { subtitle: 'Search everything you and your agents did: chats, requests, answers, commits and memories. Ask in your own words; a period in the question is understood.' })} actions={<button type="button" className="btn btn-sm" onClick={() => setImporting(true)}>Import chats</button>} />
      {importing && <HistoryImportBlade onClose={() => setImporting(false)} />}
      {folded ? (
        <PageCard className="hx-search hx-search--folded">
          <button type="button" className="hx-fold-summary" aria-expanded={false} aria-controls="history-search" title="Show the search bar" onClick={() => setFolded(false)} data-testid="history-bar-summary">
            <Icon name="search" />
            <span className="hx-fold-query">{text || 'All history'}</span>
            <span className="hx-fold-period"><Icon name="calendar" /> {PERIOD_LABEL[period]}{filtered ? ` · ${Object.keys(filters).length} filters` : ''}</span>
            <Icon name="chevron-down" className="hx-fold-chevron" />
          </button>
        </PageCard>
      ) : (
      <PageCard className="hx-search">
        <form id="history-search" className="history-filters" onSubmit={submit} role="search" data-testid="history-filters">
          <div className="history-ask">
            <div className="search-field search-field--grow hx-field">
              <Icon name="search" />
              <input type="search" className="search-input" aria-label="Search all history" placeholder="Ask or search: “what did I do yesterday?”, a topic, file, symbol or commit" value={draft} onChange={(e) => setDraft(e.target.value)} />
            </div>
            <button type="submit" className="btn hx-go">Search</button>
            {(text || filtered) && <button type="button" className="btn btn-subtle" onClick={clear}>Clear</button>}
            <button type="button" className="btn btn-subtle btn-icon hx-fold" aria-expanded aria-controls="history-search" aria-label="Hide the search bar" title="Hide the search bar" onClick={() => setFolded(true)} data-testid="history-bar-fold"><Icon name="chevron-up" /></button>
          </div>
          <div className="hx-toolbar">
            <div className="history-periods" role="radiogroup" aria-label="Period">
              {PERIODS.map((p) => (
                <button key={p} type="button" role="radio" aria-checked={period === p} className="segmented-item" onClick={() => pickPeriod(p)}>{PERIOD_LABEL[p]}</button>
              ))}
            </div>
            <span className="hx-range"><Icon name="calendar" /> {range}</span>
          </div>
          {period === 'custom' && (
            <div className="history-dates">
              <label>From <input type="date" value={from} onChange={(e) => { setFrom(e.target.value); setPeriodByHand(true); }} /></label>
              <label>To <input type="date" value={to} onChange={(e) => { setTo(e.target.value); setPeriodByHand(true); }} /></label>
            </div>
          )}
          <details className="history-more-filters" open={filtered}>
            <summary><Icon name="filter" /> Filters{filtered ? ` (${Object.keys(filters).length})` : ''}</summary>
            <div className="history-more">
              <input aria-label="Agent" placeholder="Agent: claude, copilot, cursor" value={filterDraft.agent} onChange={(e) => setFilterDraft({ ...filterDraft, agent: e.target.value })} />
              <input aria-label="Folder or project" placeholder="Folder or project" value={filterDraft.folder} onChange={(e) => setFilterDraft({ ...filterDraft, folder: e.target.value })} />
              <input aria-label="Commit" placeholder="Commit hash or subject" value={filterDraft.commit} onChange={(e) => setFilterDraft({ ...filterDraft, commit: e.target.value })} />
              <input aria-label="Session" placeholder="Session or chat id" value={filterDraft.session} onChange={(e) => setFilterDraft({ ...filterDraft, session: e.target.value })} />
            </div>
          </details>
        </form>
      </PageCard>
      )}
      {text
        ? <Answer text={text} previous={previous} period={period} start={start} end={end} filters={filters} links={links} />
        : <PeriodDays period={period} start={start} end={end} filters={filters} links={links} />}
    </PageShell>
  );
}

/** The timeline while the first days load: a rail with placeholder rows. */
function TimelineSkeleton() {
  return (
    <div className="hx-timeline hx-timeline--loading" aria-busy="true" aria-label="Loading the history">
      <div className="hx-day-head"><span className="skeleton" style={{ width: 220, height: 16 }} /></div>
      <ol className="hx-rail" aria-hidden="true">
        {/* fixed-list: five placeholder rows */}
        {[72, 54, 88, 46, 64].map((w, i) => (
          <li key={i} className="hx-item">
            <span className="hx-time"><span className="skeleton" style={{ width: 34, height: 10 }} /></span>
            <span className="hx-node hx-node--ghost" />
            <div className="hx-card hx-card--ghost"><span className="skeleton" style={{ width: `${w}%`, height: 12 }} /><span className="skeleton" style={{ width: `${w - 24}%`, height: 10 }} /></div>
          </li>
        ))}
      </ol>
    </div>
  );
}

function Empty({ icon, title, children }: { icon: string; title: string; children?: ReactNode }) {
  return (
    <PageCard className="hx-empty">
      <span className="hx-empty-icon"><Icon name={icon} /></span>
      <PageEmpty title={title}>{children}</PageEmpty>
    </PageCard>
  );
}

/** Every chat and commit of the period, newest day first; older weeks load while scrolling. */
/** The estimated height of a week before it is drawn; a drawn week is measured. */
const WEEK_PX = 240;
/** How long live changes have to settle before the older weeks on screen are read again. */
const OLDER_WEEKS_REFRESH_MS = 1_500;

/**
 * The days of a period as one virtual list of week windows, newest first: the scrollbar spans the
 * whole period at once, only the weeks in view are drawn, and only those are read (one ax_history
 * call per week). "All time" starts at the first turn or commit ax knows of.
 */
function PeriodDays({ period, start, end, filters, links }: { period: Period; start: string; end: string; filters: Record<string, string>; links: SessionLinks }) {
  const connection = useActiveConnection();
  const firstRead = useQuery('ax_history', period === 'all' ? { first: true } : null, { maxAgeMs: 300_000 });
  const firstContent = firstRead.result && !firstRead.result.isError ? firstRead.result.structuredContent as Record<string, unknown> | null : null;
  const firstMs = firstContent && typeof firstContent.firstMs === 'number' ? firstContent.firstMs : null;
  // An environment from before `first` answers without firstMs: two years back, then.
  const from = period !== 'all' ? start
    : firstMs !== null ? (dayOf(firstMs) > start ? dayOf(firstMs) : start)
    : firstRead.result || firstRead.error ? dayOf(Date.parse(`${end}T12:00:00`) - 730 * 86_400_000)
    : null;
  const head = windowOf(from ?? start, end);
  const args = useMemo(() => ({ since: head.since, until: head.until, limit: 2000, ...AS_JSON, ...filters }), [head.since, head.until, filters]);
  const query = useQuery('ax_history', from === null ? null : args, { maxAgeMs: 30_000 });
  const answer = readHistory(query.result);
  const count = windowCount(from ?? start, end);
  const key = `${period}|${from}|${end}|${JSON.stringify(filters)}`;
  const seed = useMemo(() => (answer?.kind === 'overview' ? { key, rows: [answer.days], total: count } : null),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [query.result, key, count]);
  const source = useRangeSource<HistoryDay[]>({
    key,
    pageSize: 1,
    seed,
    enabled: from !== null && answer?.kind === 'overview',
    load: async (offset) => {
      const w = windowAt(from ?? start, end, offset);
      const result = await callTool(connection.id, 'ax_history', { since: w.since, until: w.until, limit: 2000, ...AS_JSON, ...filters });
      const page = readHistory(result);
      if (!page || page.kind !== 'overview') throw new Error(result.isError ? result.text.split('\n')[0] || 'The environment refused the call' : 'This part of the history could not be read.');
      return { rows: [page.days], total: count };
    },
  });
  const win = useVirtualWindow({ count: source.total ?? 0, estimate: WEEK_PX, overscan: 1, measure: true, onRange: source.request, resetKey: key });
  // F-032: the newest week is the head query, which the live feed reads again on every new chat or
  // turn. The older weeks loaded while scrolling are read again too, once the changes settle.
  const refreshOlder = source.refresh;
  const headAt = useRef(query.at);
  useEffect(() => {
    if (!refreshOlder || headAt.current === query.at) return undefined;
    const first = headAt.current === 0;
    headAt.current = query.at;
    if (first) return undefined;
    const timer = window.setTimeout(() => refreshOlder(1), OLDER_WEEKS_REFRESH_MS);
    return () => window.clearTimeout(timer);
  }, [query.at, refreshOlder]);
  const list = useCallback((el: HTMLOListElement | null) => { win.topRef(el); win.scrollerRef(scrollParentOf(el)); }, [win.topRef, win.scrollerRef]); // eslint-disable-line react-hooks/exhaustive-deps
  if (from === null || query.loading) return <TimelineSkeleton />;
  if (query.error || (query.result && !answer)) return <Empty icon="warning" title="The history could not be read">{query.error ? query.error.split('\n')[0] : 'The answer was not in the expected form.'} <button type="button" className="btn btn-subtle btn-sm" onClick={() => void query.refetch()}>Try again</button></Empty>;
  const quiet = count === 1 && answer?.kind === 'overview' && answer.days.length === 0;
  const weeks = rangeOf(win.start, win.end);
  return (
    <div className="hx-timeline history-days" data-testid="history-days">
      {quiet && <Empty icon="history" title="Nothing in this period">No chat or commit matches. Only chats that ax recorded or imported are kept; pick a longer period or clear the filters.</Empty>}
      {!quiet && (
        <ol ref={list} className="hx-weeks vlist" aria-label="Weeks, newest first" {...virtualAttrs(source, win)}>
          <li className="vlist-spacer" aria-hidden="true" style={{ height: win.before }} />
          {weeks.map((i) => {
            const days = source.row(i);
            const w = windowAt(from, end, i);
            const failed = days === undefined ? source.failedAt(i) : null;
            const quietWeek = days !== undefined && days.length === 0;
            return (
              <li key={i} className={`hx-week${quietWeek ? ' hx-week--quiet' : ''}`} data-vindex={i} aria-label={`${weekday(w.since)} – ${weekday(w.until)}`}>
                {failed !== null
                  ? <div className="hx-week-failed" role="alert"><Icon name="warning" /><span>{weekday(w.since)} – {weekday(w.until)} could not be read: {failed}</span><button type="button" className="btn btn-subtle btn-sm" onClick={source.retry}>Try again</button></div>
                  : days === undefined
                    ? <div className="hx-week-loading" aria-busy="true"><PlaceholderBar width={40} /><PlaceholderBar width={70} /><PlaceholderBar width={55} /></div>
                    : quietWeek
                      // A week without chats or commits: one compact line.
                      ? <p className="hx-week-quiet hint">No activity {dayLabel(w.since)} – {dayLabel(w.until)}</p>
                      : days.map((d) => <DaySection key={d.day} day={d} links={links} />)}
              </li>
            );
          })}
          <li className="vlist-spacer" aria-hidden="true" style={{ height: win.after }} />
        </ol>
      )}
      {/* The oldest week is the end of the list: said, never more placeholders. */}
      {!quiet && period === 'all' && <p className="hx-start" data-testid="history-start"><Icon name="history" /> Start of history ({weekday(from)})</p>}
    </div>
  );
}

/** One day: a sticky header with its counts, then its chats and commits on a rail, newest first. */
function DaySection({ day, links }: { day: HistoryDay; links: SessionLinks }) {
  const items = useMemo(() => timelineOf(day), [day]);
  const rel = relativeDay(day.day, Date.now());
  return (
    <section className="hx-day history-day" aria-label={weekday(day.day)}>
      <header className="hx-day-head">
        <h2 className="hx-day-title">{rel && <span className="hx-day-rel">{rel}</span>}{weekday(day.day)}</h2>
        <div className="hx-day-stats" aria-label="Day totals">
          {day.chats.length > 0 && <span className="hx-stat hx-stat--chat"><Icon name="comment-discussion" />{plural(day.chats.length, 'chat')}</span>}
          {day.requests > 0 && <span className="hx-stat"><Icon name="account" />{plural(day.requests, 'request')}</span>}
          {day.commits.length > 0 && <span className="hx-stat hx-stat--commit"><Icon name="git-commit" />{plural(day.commits.length, 'commit')}</span>}
        </div>
      </header>
      <ol className="hx-rail">
        {/* fixed-list: one day's items; the week around them is the row of the virtual list */}
        {items.map((item) => <TimelineRow key={itemKey(item)} item={item} day={day} links={links} />)}
      </ol>
    </section>
  );
}

const itemKey = (item: TimelineItem) => (item.kind === 'chat' ? `chat|${item.chat.project}|${item.chat.session}` : item.kind === 'commit' ? `commit|${item.commit.hash}|${item.commit.folder ?? ''}` : `burst|${item.commits[0]!.hash}`);

function TimelineRow({ item, day, links }: { item: TimelineItem; day: HistoryDay; links: SessionLinks }) {
  if (item.kind === 'chat') return <ChatItem chat={item.chat} day={day} links={links} startOpen={day.chats.length === 1 && day.commits.length < 4} />;
  if (item.kind === 'commit') {
    return (
      <li className="hx-item hx-item--commit">
        <time className="hx-time" dateTime={new Date(item.atMs).toISOString()}>{time(item.atMs)}</time>
        <span className="hx-node"><Icon name="git-commit" /></span>
        <div className="hx-card hx-card--flat"><CommitLine commit={item.commit} /></div>
      </li>
    );
  }
  return <BurstItem item={item} />;
}

/** A model answer that says it found nothing. */
const NOTHING_FOUND = /^(👍\s*)?(ik vond niets|ik heb niets gevonden|niets gevonden|ik heb geen|er (was|waren) geen|i found nothing|nothing found|i could not find|i did not have|i didn't have|there (was|were) no)/i;
const dayLabel = (day: string) => new Date(`${day}T12:00:00`).toLocaleDateString(UI_LOCALE, { weekday: 'short', day: 'numeric', month: 'short' });

function CommitLine({ commit, withTime = false }: { commit: HistoryCommit; withTime?: boolean }) {
  // The hash and any "(#564)" in the subject link to the commit's forge when its remote is known.
  const repo = useMemo(() => remoteToWeb(commit.remote ?? null), [commit.remote]);
  return (
    <div className="hx-commit">
      {withTime && <time className="hx-commit-time">{time(commit.atMs)}</time>}
      <HashChip hash={commit.hash} repo={repo} />
      <span className="hx-commit-subject" title={commit.subject}><RefText text={commit.subject} repo={repo} /></span>
      {commit.folder && <span className="hx-repo" title={commit.folder}><Icon name="repo" />{folderName(commit.folder)}</span>}
    </div>
  );
}

/** Commits made in a row, folded: the count, the time span and the repositories; open for the list. */
function BurstItem({ item }: { item: Extract<TimelineItem, { kind: 'burst' }> }) {
  const repos = burstRepos(item.commits);
  return (
    <li className="hx-item hx-item--commit hx-item--burst">
      <time className="hx-time" dateTime={new Date(item.atMs).toISOString()}>{time(item.atMs)}</time>
      <span className="hx-node hx-node--count" aria-hidden="true">{item.commits.length}</span>
      <details className="hx-card hx-burst" open={item.commits.length <= 4}>
        <summary>
          <Icon name="chevron-right" className="hx-chevron" />
          <span className="hx-burst-title">{plural(item.commits.length, 'commit')}</span>
          <span className="hx-burst-span">{time(item.firstMs)} – {time(item.atMs)}</span>
          {/* fixed-list: the repositories of one burst, at most three */}
          {repos.slice(0, 3).map((r) => <span key={r} className="hx-repo"><Icon name="repo" />{r}</span>)}
          <span className="hx-burst-preview">{item.commits[0]!.subject}</span>
        </summary>
        <VirtualItems items={item.commits} what="commits">{(shown) => (
          <ul className="hx-commits">
            {shown.map((c) => <li key={`${c.hash}|${c.folder ?? ''}`}><CommitLine commit={c} withTime /></li>)}
          </ul>
        )}</VirtualItems>
      </details>
    </li>
  );
}

/** A chat on the timeline: its title, agent, folder and requests; open for its requests, files, commits and memories. */
function ChatItem({ chat, day, links, startOpen }: { chat: HistoryChat; day: HistoryDay; links: SessionLinks; startOpen: boolean }) {
  const [open, setOpen] = useState(startOpen);
  const latest = Math.max(0, ...chat.turns.map((t) => t.atMs));
  const firstAt = Math.min(...chat.turns.map((t) => t.atMs));
  const raw = chat.title || chat.turns[chat.turns.length - 1]?.request || '';
  const title = (cleanMarkupTitle(raw)?.title ?? raw) || 'Untitled chat';
  const folder = chat.sourceDir ?? chat.project;
  return (
    <li className="hx-item hx-item--chat">
      <time className="hx-time" dateTime={new Date(latest).toISOString()}>{time(latest)}</time>
      <span className="hx-node"><Icon name="comment-discussion" /></span>
      <details className="hx-card hx-chat history-chat" open={open} onToggle={(e) => setOpen(e.currentTarget.open)}>
        <summary>
          <Icon name="chevron-right" className="hx-chevron" />
          <span className="hx-chat-title history-chat-title" title={title}>{title}</span>
          <span className="hx-chat-meta">
            {chat.agent && <Badge icon="hubot" label={chat.agent} tone="info" />}
            {folder && <span className="hx-repo" title={folder}><Icon name="folder" />{folderName(folder)}</span>}
            <span className="hx-count">{plural(chat.turns.length, 'request')}</span>
            {chat.turns.length > 1 && <span className="hx-count">{time(firstAt)} – {time(latest)}</span>}
          </span>
        </summary>
        {open && <ChatDetail chat={chat} day={day} links={links} title={title} />}
      </details>
    </li>
  );
}

/** One request and its answer, with Show more for text longer than the row shows. */
function TurnRow({ turn, onFull }: { turn: HistoryTurn; onFull: (() => void) | null }) {
  const [more, setMore] = useState(false);
  const head = turnHeadline(turn);
  const long = head.title.length > 220 || (head.answer?.length ?? 0) > 220;
  const clipped = looksClipped(turn.request) || looksClipped(turn.answer);
  return (
    <li className="hx-turn">
      <time className="hx-turn-time">{time(turn.atMs)}</time>
      <div className={`hx-turn-body${more ? ' hx-turn-body--open' : ''}`}>
        <p className="hx-turn-request history-request">{head.title}{head.note && <span className="hx-turn-note"> · {head.note}</span>}</p>
        {head.answer && <p className="hx-turn-answer history-answer"><Icon name="sparkle" />{head.answer}</p>}
        {(long || clipped) && (
          <div className="hx-turn-more">
            {long && <button type="button" className="hx-link" onClick={() => setMore(!more)}>{more ? 'Show less' : 'Show more'}</button>}
            {clipped && onFull && <button type="button" className="hx-link" onClick={onFull}>Read the full chat <Icon name="arrow-right" /></button>}
          </div>
        )}
      </div>
    </li>
  );
}

/** The open chat: its requests as a small timeline, the files it touched, the commits that followed and its memories. */
function ChatDetail({ chat, day, links, title }: { chat: HistoryChat; day: HistoryDay; links: SessionLinks; title: string }) {
  const query = useQuery('ax_sessions', links.canSession || links.canVault ? { action: 'get', id: chat.session } : null, { maxAgeMs: 60_000 });
  const detail = useMemo(() => (query.result && !query.result.isError ? sessionDetailFrom(query.result.structuredContent) : null), [query.result]);
  const turns = useMemo(() => [...chat.turns].sort((a, b) => a.atMs - b.atMs), [chat.turns]);
  const followed = useMemo(() => commitsAfterChat(chat, day.commits), [chat, day.commits]);
  const open = links.canSession ? () => links.toSession(chat.session) : null;
  const files = detail?.session.files ?? [];
  const memories = detail?.memories ?? [];
  const split = useMemo(() => splitChatMemories(memories), [memories]);
  const openMemory = links.canVault ? (id: string) => links.toMemory(id) : null;
  return (
    <div className="hx-chat-body">
      <div className="hx-chat-section">
        <h3 className="hx-section-title">Requests</h3>
        <VirtualItems items={turns} what="requests">{(shown) => (
          <ol className="hx-turns history-turns">
            {shown.map((t) => <TurnRow key={t.turn || t.atMs} turn={t} onFull={open} />)}
          </ol>
        )}</VirtualItems>
      </div>
      {(files.length > 0 || query.loading) && (
        <div className="hx-chat-section">
          <h3 className="hx-section-title">Files touched</h3>
          {query.loading ? <span className="skeleton" style={{ width: 240, height: 12 }} /> : (
            <VirtualItems items={files} what="files">{(shown) => (
              <ul className="hx-chips">{shown.map((f) => <li key={f}><span className="hx-file mono" title={f}><Icon name="file" />{f}</span></li>)}</ul>
            )}</VirtualItems>
          )}
        </div>
      )}
      {followed.length > 0 && (
        <div className="hx-chat-section">
          <h3 className="hx-section-title">Commits that followed</h3>
          <VirtualItems items={followed} what="commits">{(shown) => (
            <ul className="hx-commits">{shown.map((c) => <li key={`${c.hash}|${c.folder ?? ''}`}><CommitLine commit={c} withTime /></li>)}</ul>
          )}</VirtualItems>
        </div>
      )}
      {split.files.length > 0 && (
        <div className="hx-chat-section">
          <h3 className="hx-section-title">Files changed in this chat</h3>
          <ChangedFileTree stateKey={chat.session} files={split.files} onOpen={openMemory ? (f) => openMemory(f.memoryId) : null} />
        </div>
      )}
      {split.others.length > 0 && (
        <div className="hx-chat-section">
          <h3 className="hx-section-title">Memories from this chat</h3>
          <VirtualItems items={split.others} what="memories">{(shown) => (
            <ul className="hx-memories">{shown.map((m) => (
              <li key={m.id}>
                {openMemory
                  ? <button type="button" className="hx-memory hx-link-row" onClick={() => openMemory(m.id)}><Icon name={m.kind === 'turn' ? 'comment' : 'lightbulb'} /> <span className="hx-memory-title">{m.title}</span></button>
                  : <span className="hx-memory"><Icon name={m.kind === 'turn' ? 'comment' : 'lightbulb'} /> <span className="hx-memory-title">{m.title}</span></span>}
                {m.session && <SessionLink id={m.session} max={40} className="hx-memory-session" />}
              </li>
            ))}</ul>
          )}</VirtualItems>
        </div>
      )}
      <footer className="hx-chat-foot">
        <SessionLink id={chat.session} hint={title} link={ideOpenLink(chat.agent, chat.sourceDir)} onOpen={open} className="hx-chat-session" />
        <span className="hx-chat-actions">
          {open && <button type="button" className="btn btn-secondary btn-sm" onClick={open}><Icon name="comment-discussion" /> Open session</button>}
          {links.canVault && memories.length > 0 && <button type="button" className="btn btn-subtle btn-sm" onClick={() => links.toVault(chat.session)}><Icon name="database" /> Its memories</button>}
          {links.canLog && <button type="button" className="btn btn-subtle btn-sm" onClick={() => links.toLog(chat.session)}><Icon name="output" /> Its calls</button>}
        </span>
      </footer>
    </div>
  );
}

/** A row in a result list: when, an icon node, and what was found. */
function Hit({ icon, tone, when, title, children }: { icon: string; tone: 'chat' | 'commit' | 'memory'; when: string; title?: string; children: ReactNode }) {
  return (
    <li className={`hx-item hx-item--${tone}`}>
      <time className="hx-time hx-time--wide" title={title}>{when}</time>
      <span className="hx-node"><Icon name={icon} /></span>
      <div className="hx-card hx-card--flat hx-hit">{children}</div>
    </li>
  );
}

/**
 * The answer to a question or search, from all history (or the chosen period):
 * the days a period in the question names, or the turns, commits and chats that
 * hold its words, and the memories found by words or meaning. A period the
 * question names wins over the period buttons; a question about time spent is
 * worked out from the request times. Every line of an answer cites its sources.
 */
function Answer({ text, previous = '', period, start, end, filters, links }: { text: string; previous?: string; period: Period; start: string; end: string; filters: Record<string, string>; links: SessionLinks }) {
  const named = useMemo(() => questionBounds(text, Date.now()), [text]);
  const bounds: Record<string, string> = named ? (named.since && named.until ? { since: named.since, until: named.until } : {}) : periodArgs(period, start, end);
  const sinceMs = bounds.since ? Date.parse(`${bounds.since}T00:00:00`) : null;
  const untilMs = bounds.until ? Date.parse(`${bounds.until}T23:59:59.999`) : null;
  const periodName = named ? named.label : PERIOD_LABEL[period];
  // Time spent and changed files are worked out by ax, never written by the model.
  const fileQuestion = isFileQuestion(text);
  // Code, rules, calls, status, specs and notes: Ask ax routes them to its own tools (askAx.ts).
  // A follow-up without a topic of its own ("ik bedoel hoe laat") is routed as the previous question refined.
  const routed = useMemo(() => withPrevious(text, previous), [text, previous]);
  const askQuestion = !fileQuestion && !isTimeQuestion(text) && isAskAxQuestion(routed);
  const timeQuestion = isTimeQuestion(text) || fileQuestion || askQuestion;
  const lang = languageOf(text);
  // "wat deed je gisteren", "what did I do last week": a period and only frame words. ax answers
  // it with the period's own overview (chats, requests, commits), not with a search for its words.
  // "geef mij gegroepeerd alle activiteiten in een tabel" is about the period as a whole too.
  const periodOnly = onlyLayoutWords(topicOf(text).words) && (named !== null || periodFollowUp(text, Date.now()) !== null);
  const historyArgs = useMemo(() => ({ query: periodOnly ? '' : text, limit: 50, ...AS_JSON, ...bounds, ...filters, ...(previous ? { previous } : {}) }), [text, previous, periodOnly, JSON.stringify(bounds), filters]); // eslint-disable-line react-hooks/exhaustive-deps
  // A period alone needs no memory search: on a large vault it is slow and holds up the answer.
  const recallArgs = useMemo(() => (periodOnly ? null : { query: text, limit: 20, ...bounds }), [text, periodOnly, JSON.stringify(bounds)]); // eslint-disable-line react-hooks/exhaustive-deps
  const history = useQuery('ax_history', historyArgs, { maxAgeMs: 30_000 });
  const recall = useQuery('ax_recall', recallArgs, { maxAgeMs: 30_000 });
  const answer = readHistory(history.result);
  // A question about ax itself (build, index, models) is answered from ax's own state, as it comes.
  const system = history.result && !history.result.isError ? parseSystem(history.result.structuredContent, history.result.text) : null;
  const retrieval = history.result && !history.result.isError ? parseRetrieval(history.result.structuredContent) : null;
  const rawMemories = recall.result && !recall.result.isError ? parseRecall(recall.result.structuredContent) : [];
  const grounded = useEvidence(text, bounds, filters, history, rawMemories, recall.loading);
  const memories = useMemo(() => rankMemories(rawMemories, grounded.topic, sinceMs, untilMs), [rawMemories, grounded.topic, sinceMs, untilMs]);
  const entries = answer?.kind === 'search' ? grounded.entries : [];
  const chats = useMemo(() => (answer?.kind === 'search' ? rankChats(grounded.chats, grounded.topic, sinceMs, untilMs) : []), [answer, grounded.chats, grounded.topic, sinceMs, untilMs]);
  const days = answer?.kind === 'overview' ? answer.days : [];
  const growDays = useVirtualItems(days, 320);
  const growEntries = useVirtualItems(entries, 96);
  const growChats = useVirtualItems(chats, 80);
  const growMemories = useVirtualItems(memories, 80);
  const [open, setOpen] = useState<Open>(null);
  const nav = useNavigation();
  const connection = useActiveConnection();
  const waiting = history.loading || recall.loading || (answer?.kind === 'search' && grounded.waiting);
  const nothingPeriod = useMemo(() => ({ words: periodWords(periodName, lang).toLowerCase(), since: bounds.since ?? null, until: bounds.until ?? null }), [periodName, lang, bounds.since, bounds.until]); // eslint-disable-line react-hooks/exhaustive-deps
  const written = useMemo(() => (waiting || answer?.kind !== 'overview' ? [] : composeAnswer(text, answer, memories, nothingPeriod)), [waiting, text, answer, memories, nothingPeriod]);
  // A period question ("wat deed je gisteren", "what did I do last week") is answered by ax itself
  // from what it found for that period; the model only adds a grounded summary on top.
  const periodQuestion = answer?.kind === 'overview';
  // The answer is a chat with ax's model: it writes from what was found (numbered, so it cites), and a
  // follow-up gets the same evidence. Time spent and changed files are worked out by the page, never by the model.
  // A period goes as its days (the shape every ax version reads); the flat JSON of
  // ax_history reached older models as "nothing found".
  const modelHistory = answer?.kind === 'search' ? evidenceForModel(grounded.topic, grounded.evidence)
    : answer?.kind === 'overview' ? { days: answer.days } : history.result?.structuredContent;
  const modelMemories = answer?.kind === 'search' ? null : (recall.result && !recall.result.isError ? recall.result.structuredContent : null);
  // `earlierTurns`, not `conversation`: over remote MCP that key is a chat id.
  // Scopes chosen in the composer ("/" or a chip): they narrow the next questions.
  const [chosen, setChosenState] = useState<Scope[]>(() => storedScopes(text));
  useEffect(() => { setChosenState(storedScopes(text)); }, [text]);
  const setChosen = (next: Scope[]) => {
    setChosenState(next);
    try { window.sessionStorage.setItem(SCOPES_KEY, JSON.stringify({ key: text, scopes: next })); } catch { /* blocked storage: kept until the page is left */ }
  };
  const chosenArgs = scopeArgs(chosen);
  const chosenPeriod = chosen.find((x) => x.kind === 'period') ?? null;
  const [lists, setLists] = useState<Pick<ScopeCatalog, 'agents' | 'folders' | 'sessions'> | null>(null);
  const catalog: ScopeCatalog = useMemo(() => {
    const now = Date.now();
    const periods = PERIODS.filter((p) => p !== 'custom').map((p) => ({ label: PERIOD_LABEL[p], since: p === 'all' ? null : periodStart(p, now, ''), until: p === 'all' ? null : periodEnd(p, now, '') }));
    return { periods, agents: lists?.agents ?? [], folders: lists?.folders ?? [], sessions: lists?.sessions ?? [] };
  }, [lists]);
  // A topic follow-up ("kan je mij informatie geven over de animatie van de border?") is searched
  // afresh: over all time unless a period scope is set, with the other scopes. Its evidence is kept
  // per question, for the check of its answer and for ax's own answer when the model fails.
  const topics = useRef(new Map<string, { topic: Topic; evidence: Evidence[]; text: string }>());
  const lastAsked = useRef(text);
  useEffect(() => { lastAsked.current = text; }, [text]);
  const isTopic = (q: string) => q.trim() !== text.trim() && isTopicFollowUp(q, topicOf(q).words, Date.now());
  const topicSearch = async (q: string) => {
    const topic = topicOf(q);
    const terms = searchTerms(topic, 4).map((t) => [t, ...chosenArgs.terms].join(' '));
    const sources = new Set(chosenArgs.sources);
    const all = sources.size === 0;
    const results = all || sources.has('chats') || sources.has('commits')
      ? await Promise.all(terms.map((t) => callTool(connection.id, 'ax_history', { query: t, limit: 20, ...AS_JSON, ...chosenArgs.args, ...filters }).catch(() => null)))
      : [];
    const recall = all || sources.has('vault') || sources.has('project-memory')
      ? await callTool(connection.id, 'ax_recall', { query: topic.terms.slice(0, 8).join(' '), limit: 20, ...(chosenArgs.args.since ? { since: chosenArgs.args.since } : {}), ...(chosenArgs.args.until ? { until: chosenArgs.args.until } : {}) }).catch(() => null)
      : null;
    const mems = recall && !recall.isError ? parseRecall(recall.structuredContent) : [];
    const keep = (e: Evidence) => all || (e.kind === 'commit' ? sources.has('commits') : e.kind === 'memory' ? sources.has('vault') || sources.has('project-memory') : sources.has('chats'));
    const evidence = gatherEvidence(topic, results.map(readHistory), mems, remoteOf(results.map((r) => (r && !r.isError ? r.structuredContent : null)))).filter(keep);
    const found = { topic, evidence, text: evidenceText(evidence) };
    topics.current.set(q.trim(), found);
    return found;
  };
  const requestFor = async (question: string, earlierTurns: ContextTurn[]) => {
    if (!isTopic(question)) return { ...startArgs(question, modelHistory, modelMemories), earlierTurns };
    const found = await topicSearch(question);
    return { ...startArgs(question, evidenceForModel(found.topic, found.evidence), null), earlierTurns };
  };
  const pageReaction = system ? '⚙️' : askQuestion ? '🧭' : fileQuestion ? '📁' : timeQuestion ? '⏱️' : answer?.kind === 'search' ? (grounded.evidence.filter((e) => e.kind === 'commit').length >= 5 ? '🎉' : grounded.evidence.length > 0 ? '🔍' : '🤔') : fallbackReaction(answer, memories);
  const pageReply = system
    ? <div className="ga-system" data-testid="system-answer"><Markdown text={system.text} /></div>
    : askQuestion
    ? <AskAxAnswer question={routed} />
    : fileQuestion
    ? <PeriodFilesAnswer since={bounds.since ?? null} until={bounds.until ?? null} filters={filters} days={answer?.kind === 'overview' ? answer.days : null} path={fileAsk(text)?.kind === 'files' ? (fileAsk(text) as { path: string | null }).path : null} periodName={periodWords(periodName, lang)} lang={lang} />
    : timeQuestion
    ? <TimeSpentAnswer since={bounds.since ?? null} until={bounds.until ?? null} periodName={periodName} lang={lang} filters={filters} links={links} />
    : answer?.kind === 'search'
      ? <><RetrievalNote retrieval={retrieval} /><GroundedAnswer topic={grounded.topic} evidence={grounded.evidence} lang={lang} model={null} repo={grounded.repo} links={links} /></>
      : <Typewriter paragraphs={written} />;
  const pageText = system ? system.text : answer?.kind === 'search' && !timeQuestion
    ? [answerIntro(grounded.topic, answerItems(grounded.evidence), lang), ...answerItems(grounded.evidence).map((i) => `- ${i.text}`)].join('\n')
    : written.join('\n\n') || text;
  // Every model answer, a follow-up too, passes the same check against the evidence the model got.
  // A period's summary is checked against everything the model was given for it (every chat,
  // request and commit of the period), not only against ax's short own answer.
  const periodEvidence = useMemo(() => (periodQuestion ? `${pageText}\n${JSON.stringify(history.result?.structuredContent ?? '')}` : null), [periodQuestion, pageText, history.result]);
  const evidence = answer?.kind === 'search' ? evidenceText(grounded.evidence) : periodEvidence;
  // Nothing left after the check is no answer at all (''), so ax's own answer stands in for it.
  const ground = evidence !== null ? (t: string, _done: boolean, question?: string) => {
    const own = question ? topics.current.get(question.trim()) : undefined;
    if (own) {
      const c = checkAnswer(t, own.text, own.topic.words.join(' '), languageOf(question!));
      return c.empty ? '' : c.text;
    }
    const checked = checkAnswer(t, evidence, answer?.kind === 'search' ? grounded.topic.words.join(' ') : text, lang);
    // "Ik vond niets over …" while ax found the period's work is no answer either.
    return checked.empty || (periodQuestion && NOTHING_FOUND.test(checked.text.trim())) ? '' : checked.text;
  } : undefined;
  // A follow-up that asks about the same period again gets ax's own answer when the model fails.
  const pageAnswer = { text: pageText, reaction: pageReaction };
  // ax's own answer for the chat's period, in the language of the message it answers.
  const ownText = (question: string) => (answer?.kind === 'overview' ? composeAnswer(question, answer, memories, nothingPeriod).join('\n\n') : pageText);
  // When the model gives nothing usable, a follow-up gets ax's own answer for the chat's period
  // and topic, unless it names another period; "could not answer" only when there is no data.
  const fallbackFor = (question: string, first: boolean) => {
    if (first) return pageAnswer;
    // A topic of its own: ax's own answer from what it found for that topic, never the period's overview.
    const own = topics.current.get(question.trim());
    if (own) {
      const items = answerItems(own.evidence);
      return { text: [answerIntro(own.topic, items, languageOf(question)), ...items.map((i) => `- ${i.text}`)].join('\n'), reaction: null };
    }
    if (isTopic(question)) return null;
    const again = questionBounds(question, Date.now());
    if (again && (!named || again.label !== named.label)) return null;
    return answer || timeQuestion ? { text: ownText(question), reaction: null } : null;
  };
  // Another period in a follow-up ("wat gebeurde er vandaag?"): ax reads and answers that period.
  const periodAnswer = async (question: string): Promise<string | null> => {
    const b = questionBounds(question, Date.now());
    if (!b) return null;
    const r = await callTool(connection.id, 'ax_history', { query: '', limit: 200, ...AS_JSON, ...(b.since && b.until ? { since: b.since, until: b.until } : {}), ...filters }).catch(() => null);
    const parsed = r ? readHistory(r) : null;
    if (!parsed) return null;
    const words = periodWords(b.label, languageOf(question)).toLowerCase();
    return composeAnswer(question, parsed, [], { words, since: b.since, until: b.until }).join('\n\n');
  };
  // The period of the chat: the page's own, until an answer moves it ("toon dat van vandaag in een
  // tabel"). The chat's answers keep it (chatPeriod), so the composer chip and follow-ups agree.
  const ownPeriod: ChatPeriod = { label: named?.label ?? periodName, since: bounds.since ?? null, until: bounds.until ?? null };
  const isOwn = (p: ChatPeriod) => p.label === ownPeriod.label && (p.since ?? null) === ownPeriod.since && (p.until ?? null) === ownPeriod.until;
  const periodInWords = (lang: 'nl' | 'en', p: ChatPeriod) => {
    if (!p.since) return null;
    const day = (d: string) => new Date(`${d}T12:00:00`).toLocaleDateString(lang === 'nl' ? 'nl-NL' : UI_LOCALE, { weekday: 'long', day: 'numeric', month: 'long' });
    const until = p.until && p.until !== p.since ? ` – ${day(p.until)}` : '';
    return `${periodWords(p.label, lang).toLowerCase()} (${day(p.since)}${until})`;
  };
  // The days of a period: the page's own answer for its own period, else read from ax.
  const daysOf = async (p: ChatPeriod): Promise<HistoryAnswer | null> => {
    if (isOwn(p) && answer?.kind === 'overview' && !chosenArgs.args.agent && !chosenArgs.args.folder && !chosenArgs.args.fromSession) return answer;
    const { since: _s, until: _u, ...narrow } = chosenArgs.args;
    const r = await callTool(connection.id, 'ax_history', { query: '', limit: 200, ...AS_JSON, ...(p.since && p.until ? { since: p.since, until: p.until } : {}), ...filters, ...narrow }).catch(() => null);
    const parsed = r ? readHistory(r) : null;
    return parsed?.kind === 'overview' ? parsed : null;
  };
  // ax answers these itself, before any model: a correction about the date, files and code,
  // a layout of a period ("in een tabel", "gegroepeerd", "toon de commits", with or without
  // naming another period), and the same or another period again.
  const ownAnswer = async (question: string, first: boolean, moved: ChatPeriod | null) => {
    const lang = languageOf(question);
    // The question before this one in the chat: a follow-up without a topic refines it.
    const prev = first ? previous : lastAsked.current;
    lastAsked.current = question;
    const refined = withPrevious(question, prev);
    // About ax itself ("en wanneer was de laatste index dan gedaan?"): ax answers from its own state.
    if (!first && maybeSystemQuestion(refined)) {
      const r = await callTool(connection.id, 'ax_history', { query: question, ...(prev ? { previous: prev } : {}), limit: 1, ...AS_JSON }).catch(() => null);
      const sys = r && !r.isError ? parseSystem(r.structuredContent, r.text) : null;
      if (sys) return { text: sys.text, reaction: '⚙️' };
    }
    // A period scope set in the composer wins over the period the chat is about.
    const current: ChatPeriod = chosenPeriod ? { label: chosenPeriod.label, since: chosenPeriod.since ?? null, until: chosenPeriod.until ?? null } : moved ?? ownPeriod;
    // Code, specs and rules as the source: Ask ax looks the question up with ax's own tools.
    if (!first && chosenArgs.sources.some((x) => x === 'code' || x === 'specs' || x === 'rules') && !chosenArgs.sources.some((x) => x === 'chats' || x === 'commits')) return { text: question, reaction: null, view: 'ask' };
    // A topic of its own goes to the model with its own search (requestFor), not the period's overview.
    if (!first && isTopic(question)) return null;
    const again: ChatPeriod | null = questionBounds(question, Date.now());
    // A period in the question wins over a period chip: the chip then shows the question's period.
    if (!first && again && chosenPeriod) setChosen(chosen.filter((x) => x.kind !== 'period'));
    const pf = periodFollowUp(question, Date.now());
    // The first question is the page's own; only a layout asked in the search box is laid out here.
    if (first && !(pf && !pf.files && answer?.kind === 'overview')) return null;
    const fix = correctionAnswer(question, Date.now(), periodInWords(lang, current), lang, UI_LOCALE);
    if (fix) return { text: fix, reaction: null };
    const bare = topicOf(question).words.length === 0;
    // Files ("welke bestanden…", "wat is er aan X veranderd") and code ("laat de code van X zien"):
    // ax's own data as a tree with diffs, or the source in colour.
    const fa = fileAsk(question);
    if (fa?.kind === 'code') return { text: `\`${fa.symbol}\``, reaction: null, view: `code:${fa.symbol}` };
    if (fa?.kind === 'files') {
      const b = again ?? current;
      const shape = pf?.layout === 'tree' || pf?.layout === 'list' ? pf.layout : null;
      const words = periodWords(b.label, lang);
      const text = fa.path ? (lang === 'nl' ? `Wijzigingen aan ${fa.path}, ${words.toLowerCase()}` : `Changes to ${fa.path}, ${words.toLowerCase()}`) : (lang === 'nl' ? `Gewijzigde bestanden, ${words.toLowerCase()}` : `Changed files, ${words.toLowerCase()}`);
      return { text, reaction: null, period: b, view: `files:${JSON.stringify({ lang, label: b.label, since: b.since ?? null, until: b.until ?? null, path: fa.path, shape })}` };
    }
    if (pf) {
      const target = again ?? current;
      const parsed = await daysOf(target);
      if (parsed?.kind === 'overview') {
        // Grouped by feature, as a table when asked so; at once, without the model.
        if (pf.layout === 'groups') return { text: pf.shape === 'table' ? groupsTable(periodRows(parsed.days), lang) : groupsAnswer(periodRows(parsed.days), lang), reaction: null, period: target };
        const asked = layoutAsk(question);
        const ask = asked ? { ...asked, only: asked.only ?? pf.only } : { shape: pf.layout === 'table' ? 'table' as const : 'list' as const, only: pf.only, group: null, oldestFirst: false };
        const text = layoutAnswer(parsed, ask, lang, time, dayLabel);
        if (text) {
          // A table, list or tree of the period's chats and commits as components (the Markdown stays the copied text).
          const shape = pf.shape;
          const view = !shape || ask.only || ask.group ? null : isOwn(target) ? `period:${shape}` : `periodAt:${JSON.stringify({ shape, label: target.label, since: target.since ?? null, until: target.until ?? null })}`;
          return { text, reaction: null, period: target, ...(view ? { view } : {}) };
        }
      }
    }
    if (again && isOwn(again) && bare && (periodQuestion || timeQuestion)) return { text: ownText(question), reaction: null, period: again };
    if (again && !isOwn(again)) {
      const text = await periodAnswer(question);
      if (text) return { text, reaction: null, period: again };
    }
    // A follow-up about code, rules, calls, status, specs or notes goes to Ask ax's router.
    if (!pf && isAskAxQuestion(refined)) return { text: refined, reaction: null, view: 'ask' };
    return null;
  };
  const renderAnswer = (m: ChatMessage, first: boolean, _shown: string, question: string) => {
    if (m.view === 'ask') return <div data-testid="history-reply"><AskAxAnswer question={m.text} /></div>;
    if (m.view?.startsWith('code:')) return <div data-testid="history-reply"><CodeAnswerView symbol={m.view.slice(5)} /></div>;
    if (m.view?.startsWith('files:')) {
      const v = JSON.parse(m.view.slice(6)) as { lang: 'nl' | 'en'; label: string; since: string | null; until: string | null; path: string | null; shape?: 'tree' | 'list' | null };
      // The chat's own period is already read: its commits are reused, not asked again.
      const own = answer?.kind === 'overview' && v.since === (bounds.since ?? null) && v.until === (bounds.until ?? null) ? answer.days : null;
      return <div data-testid="history-reply"><PeriodFilesAnswer since={v.since} until={v.until} filters={filters} days={own} path={v.path} periodName={periodWords(v.label, v.lang)} lang={v.lang} shape={v.shape ?? null} /></div>;
    }
    if (m.view?.startsWith('periodAt:')) {
      const v = JSON.parse(m.view.slice(9)) as { shape: Shape | 'groups'; since: string | null; until: string | null };
      return v.shape === 'groups' ? null : <div data-testid="history-reply"><PeriodReadView since={v.since} until={v.until} filters={filters} shape={v.shape} onSession={links.canSession ? links.toSession : null} /></div>;
    }
    if (m.view?.startsWith('period:')) return answer?.kind === 'overview' ? <div data-testid="history-reply"><PeriodAnswerView days={answer.days} shape={m.view.slice(7) as Shape} onSession={links.canSession ? links.toSession : null} /></div> : null;
    // A period's own answer: ax's words, then what it found as threads and commits.
    if (m.byPage && first && periodQuestion && answer?.kind === 'overview') return <div data-testid="history-reply">{pageReply}<PeriodAnswerView days={answer.days} shape="list" collapsed onSession={links.canSession ? links.toSession : null} /></div>;
    if (m.byPage) return first ? <div data-testid="history-reply">{pageReply}</div> : m.text === pageText ? <div data-testid="history-reply"><Folded>{pageReply}</Folded></div> : null;
    // A topic answer is the model's words alone: no period overview, no rows of the chat's search.
    if (system || answer?.kind !== 'search' || (!first && isTopic(question))) return null;
    const reply = { phase: m.state === 'streaming' ? 'streaming' as const : 'done' as const, text: m.text, reaction: null, tokensPerSec: m.tokensPerSec ?? 0 };
    const view = <>{first && <RetrievalNote retrieval={retrieval} />}<GroundedAnswer topic={grounded.topic} evidence={grounded.evidence} lang={lang} model={reply} repo={grounded.repo} links={links} /></>;
    return <div data-testid="history-reply">{first ? view : <Folded>{view}</Folded>}</div>;
  };
  return (
    <div className="hx-timeline history-days" data-testid="history-answer">
      {named && named.period !== period && <p className="ga-period-note hint" data-testid="history-period-note"><Icon name="calendar" /> Using {named.label} from your question{period !== 'all' || named.period === 'all' ? `, not ${PERIOD_LABEL[period]}` : ''}.</p>}
      {waiting
        ? <PageCard className="history-reply hx-reply" title="Answer"><div className="card-body"><Thinking /></div></PageCard>
        : <AnswerChat chatKey="history" seed={text} ready={!history.error && (answer !== null || timeQuestion)} requestFor={requestFor} pageFirst={timeQuestion || periodQuestion || system !== null} summarize={periodQuestion} fallback={pageAnswer} fallbackFor={fallbackFor} ownAnswer={ownAnswer} ground={ground} renderAnswer={renderAnswer} periodChip onNewChat={() => setChosen([])} scopes={{ chosen, implicit: { kind: 'period', value: ownPeriod.label, label: ownPeriod.label, since: ownPeriod.since, until: ownPeriod.until }, catalog, loading: lists === null, onChange: setChosen, onOpen: () => { void loadScopeLists(connection.id).then(setLists); } }} scope={[periodName, ...Object.entries(filters).map(([k, v]) => `${k}: ${v}`)]} title="Answer" />}
      {waiting ? null
        : history.error || !answer ? <Empty icon="warning" title="The history could not be read">{history.error ? history.error.split('\n')[0] : 'The answer was not in the expected form.'} <button type="button" className="btn btn-subtle btn-sm" onClick={() => void history.refetch()}>Try again</button></Empty>
        : answer.kind === 'overview' ? (
          <div {...growDays.box}>
            {growDays.shown.map((d) => <DaySection key={d.day} day={d} links={links} />)}
          </div>
        ) : (
          <>
            {entries.length > 0 && <PageCard className="hx-results" title="Turns and commits" description="Agent turns that worked on it and the commits that changed it, newest first.">
              <ol className="hx-rail hx-rail--card" data-testid="history-entries" {...growEntries.box}>
                {growEntries.shown.map((e) => (
                  <Hit key={`${e.kind}|${e.id}`} icon={e.kind === 'commit' ? 'git-commit' : 'comment'} tone={e.kind === 'commit' ? 'commit' : 'chat'} when={`${dayOf(e.atMs)} ${time(e.atMs)}`} title={new Date(e.atMs).toLocaleString(UI_LOCALE)}>
                    <p className="hx-hit-title history-request">
                      {e.kind === 'commit' && <HashChip hash={e.id} repo={grounded.repo} onOpen={() => setOpen({ kind: 'commit', hash: e.id })} />}
                      {e.kind === 'commit' ? e.title : <button type="button" className="ga-link" onClick={() => setOpen({ kind: 'turn', id: e.id })}>{e.title}</button>}
                      <RefChips refs={findRefs(`${e.title} ${e.outcome ?? ''}`, grounded.repo)} />
                    </p>
                    {e.outcome && <p className="hx-hit-text history-answer">{e.outcome}</p>}
                    {(e.files.length > 0 || (e.kind !== 'commit' && e.commits.length > 0)) && (
                      <ul className="hx-chips">
                        {/* fixed-list: the commits and first six files of one turn */}
                        {e.kind !== 'commit' && e.commits.slice(0, 4).map((c) => <li key={c}><HashChip hash={c} repo={grounded.repo} onOpen={() => setOpen({ kind: 'commit', hash: c })} /></li>)}
                        {e.files.slice(0, 6).map((f) => <li key={f}><button type="button" className="hx-file mono ga-file" title={`Open ${f} on the Files page`} onClick={() => nav.go('code-files', f)}><Icon name="file" />{f}</button></li>)}
                        {e.files.length > 6 && <li><span className="hx-count">+{e.files.length - 6} more</span></li>}
                      </ul>
                    )}
                  </Hit>
                ))}
              </ol>
            </PageCard>}
            {chats.length > 0 && <PageCard className="hx-results" title="Chats" description="Requests and answers in any folder that hold these words, the closest first.">
              <ol className="hx-rail hx-rail--card" data-testid="history-chats" {...growChats.box}>
                {growChats.shown.map((c, i) => (
                  <Hit key={`${c.session}|${c.atMs}|${growChats.first + i}`} icon="comment-discussion" tone="chat" when={ago(c.atMs)} title={new Date(c.atMs).toLocaleString(UI_LOCALE)}>
                    <p className="hx-hit-title history-request">{c.snippet}</p>
                    <p className="hx-hit-meta">
                      <span className="hx-count">{c.kind}</span>
                      {c.project && <span className="hx-repo" title={c.project}><Icon name="folder" />{folderName(c.project)}</span>}
                      <SessionLink id={c.session} onOpen={() => setOpen({ kind: 'chat', session: c.session, at: c.atMs, snippet: c.snippet })} action="Show the chat" max={48} />
                      <RefChips refs={findRefs(c.snippet, grounded.repo)} />
                    </p>
                  </Hit>
                ))}
              </ol>
            </PageCard>}
          </>
        )}
      {!waiting && !timeQuestion && (memories.length > 0 || recall.error) && <PageCard className="hx-results" title="Memories" description="Decisions, fixes, lessons and agent turns that match, by their words and, with semantic search on, by meaning; unconfirmed candidates last.">
        {recall.error ? <PageEmpty title="The memories could not be searched">{recall.error.split('\n')[0]}</PageEmpty> : (
          <ol className="hx-rail hx-rail--card" data-testid="history-memories" {...growMemories.box}>
            {growMemories.shown.map((m) => (
              <Hit key={m.id} icon={m.kind === 'turn' ? 'comment' : 'lightbulb'} tone="memory" when={m.createdAt ? ago(m.createdAt) : ''} title={m.createdAt ? new Date(m.createdAt).toLocaleString(UI_LOCALE) : ''}>
                <p className="hx-hit-title history-request">
                  {m.kind === 'turn' ? <button type="button" className="ga-link" onClick={() => setOpen({ kind: 'turn', id: m.id })}>{m.title}</button>
                    : links.canVault ? <button type="button" className="ga-link" onClick={() => links.toMemory(m.id)} title="Open in the Vault">{m.title}</button> : m.title}
                </p>
                {m.excerpt && m.excerpt !== m.title && <p className="hx-hit-text history-answer">{m.excerpt}</p>}
                <p className="hx-hit-meta"><span className="hx-kind">{m.kind}</span>{m.byMeaning && <span className="hx-count"><Icon name="sparkle" /> found by meaning</span>}</p>
              </Hit>
            ))}
          </ol>
        )}
      </PageCard>}
      <SourceBlade open={open} links={links} onClose={() => setOpen(null)} />
    </div>
  );
}
