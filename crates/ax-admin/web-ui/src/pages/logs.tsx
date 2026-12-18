import { Fragment, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import { useActiveConnection } from '../activeConnection';
import { callTool } from '../api';
import ContextBreakdown from '../components/ContextBreakdown';
import JsonTree from '../components/JsonTree';
import CallText from '../components/CallText';
import Badge from '../components/Badge';
import { followUpsLabel, keptNote, noiseLabel, noiseTone, percentOf, promptLine, shownPrompt } from '../callLinkModel';
import SessionLink from '../components/SessionLink';
import { arrivedIds, compact, duration, logPageFrom, logStats, savedBy, type LogEntry } from '../logModel';
import { ago, contextBreakdown, sessionContextFrom } from '../memoryModel';
import type { PageId } from '../pages';
import { callsOfSession, sessionsUnknown } from '../sessionLinkModel';
import { useSessionLinks, type SessionLinks } from '../useSessionLinks';
import { useModeAllows, useNavigation, usePersistentState, useQuery, useStore } from '../store/hooks';
import { Segmented } from '../ui/Controls';
import CountUp from '../ui/CountUp';
import { VirtualItems } from '../ui/VirtualList';
import { PlaceholderBar, placeholderWidth, RangeError, useHeldPin, useRangeSource, useVirtualWindow, virtualAttrs } from '../ui/VirtualList';
import { rangeOf } from '../virtualModel';
import Icon from '../ui/Icon';
import { useFirstRow } from '../useFirstRow';
import { PageCard, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';
import { UI_LOCALE } from '../locale.ts';
import { RefLinks } from '../projectRepo';

/** Calls per read: the window of the list fetched at a time. */
const PAGE = 100;
/** The height of one call's row, before it is measured. */
const ROW_PX = 41;
/** How long a row that just arrived keeps its mark; the sweep in shell.css fits inside it. */
const ARRIVED_MS = 1800;
const NONE_ARRIVED: ReadonlySet<number> = new Set();

/**
 * Every MCP call this environment handled for the project: what, when, how long, how big, what it saved. Open a call to see what was sent and answered, secrets masked.
 * The address can name a session ("#/activity/logs/<session id>"): the page then shows only that session's calls.
 */
export function LogsPage({ pages }: { pages: readonly PageId[] }) {
  const showRaw = useModeAllows('hardcore');
  const store = useStore();
  const [draft, setDraft] = useState('');
  const [tool, setTool] = useState('');
  const [state, setState] = useState<'all' | 'errors' | 'saving'>('all');
  const [open, setOpen] = useState<number | null>(null);
  // The open call lives in this page, not in the address. Leaving the page closes it, so every
  // arrival opens the newest call and follows it; a call kept from before would never be followed.
  const nav = useNavigation();
  const { active } = nav;
  useEffect(() => { if (!active) setOpen(null); }, [active]);
  const links = useSessionLinks(pages);
  /** Only the calls of this session, from the address; "tool:<name>" opens the page on one tool. */
  const itemTool = nav.item?.startsWith('tool:') ? nav.item.slice(5) : null;
  const session = itemTool !== null ? null : nav.item;
  useEffect(() => { if (itemTool !== null) setTool(itemTool); }, [itemTool]);
  const [byToolOpen, setByToolOpen] = usePersistentState('logs:by-tool', false);
  const connection = useActiveConnection();

  // The newest calls are read again every few seconds (the head of the list); the rest of the list is a
  // virtual list over every call that matches: its scrollbar spans them all, and only the window in
  // view is read (offset and limit), pinned to the newest call of the head so new calls do not move it.
  const outcome = state === 'errors' ? 'failed' : state === 'saving' ? 'saving' : 'all';
  const filterArgs = useMemo(() => ({ ...(tool ? { tool } : {}), ...(session ? { fromSession: session } : {}), ...(outcome !== 'all' ? { outcome } : {}) }), [tool, session, outcome]);
  const args = useMemo(() => ({ limit: PAGE, offset: 0, ...filterArgs }), [filterArgs]);
  const query = useQuery('ax_logs', args, { maxAgeMs: 10_000, refreshMs: 15_000 });
  const page = useMemo(() => logPageFrom(query.result?.structuredContent), [query.result]);
  const list = `${tool}|${session ?? ''}|${outcome}`;
  const headPin = page && page.entries.length > 0 ? page.entries[0]!.id + 1 : 0;
  const total = page ? page.total ?? page.entries.length : null;
  // The list stays as it stood at its pin: calls that arrive later wait above it until the top is in
  // view or "Show newer calls" is pressed, so the rows and the scrollbar never move while you scroll.
  const atTop = useRef<() => boolean>(() => true);
  const held = useHeldPin(list, page ? headPin : null, () => atTop.current(), query.result);
  const pin = held.pin ?? headPin;
  const key = `${list}|${pin}`;
  const seed = useMemo(() => (page && total !== null && pin === headPin ? { key, rows: page.entries, total } : null), [page, total, key, pin, headPin]);
  const source = useRangeSource<LogEntry>({
    key,
    resetKey: list,
    pageSize: PAGE,
    seed,
    enabled: page !== null && page.total !== null,
    load: async (offset, limit) => {
      const result = await callTool(connection.id, 'ax_logs', { ...filterArgs, limit, offset, ...(pin ? { before: pin } : {}) });
      const next = result.isError ? null : logPageFrom(result.structuredContent);
      if (!next) throw new Error(result.text || 'The environment refused the call');
      return { rows: next.entries, total: next.total ?? offset + next.entries.length };
    },
  });
  atTop.current = source.atTop;
  const count = source.total ?? 0;
  // The open call stays in the window while any of it is in view, however tall its details are (F-023).
  const openIndex = useMemo(() => (open === null ? null : source.loaded().find((r) => r.row.id === open)?.index ?? null),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [open, source.version, source.key]);
  const win = useVirtualWindow({ count, estimate: ROW_PX, measure: 'rows', onRange: source.request, resetKey: list, keep: openIndex });
  /** The newest calls: what the numbers above the list and the first open call are read from. */
  const head = useMemo(() => (session ? callsOfSession(page?.entries ?? [], session) : page?.entries ?? []), [page, session]);
  /** The environment records no session per call, so a session cannot be followed here. */
  const noSessions = session !== null && sessionsUnknown(page?.entries ?? []);
  const showSession = head.some((e) => e.sessionId !== null) || Boolean(session);
  const columns = showSession ? 11 : 10;
  // Arriving with no call open shows the newest one, and the page then follows the newest call until
  // the user opens or closes one. The open call is this page's own state, not the address.
  const first = useFirstRow(useMemo(() => head.map((e) => String(e.id)), [head]), page !== null && !query.loading && !query.refreshing, open === null ? null : String(open), (id) => setOpen(Number(id)), { follow: true });
  const stats = useMemo(() => logStats(head), [head]);
  const maxMs = useMemo(() => Math.max(1, ...head.map((e) => e.durationMs ?? 0)), [head]);
  const maxCalls = Math.max(1, ...stats.tools.map((t) => t.calls));

  // A call that was not in the previous answer for this same list has arrived:
  // its row gets a mark for a moment. Another filter or page starts over.
  const seen = useRef<{ list: string; ids: ReadonlySet<number> } | null>(null);
  const [arrived, setArrived] = useState(NONE_ARRIVED);
  useEffect(() => {
    if (!page) return undefined;
    const fresh = arrivedIds(seen.current?.list === list ? seen.current.ids : null, page.entries);
    seen.current = { list, ids: new Set(page.entries.map((e) => e.id)) };
    setArrived(fresh.size ? fresh : NONE_ARRIVED);
    if (!fresh.size) return undefined;
    const timer = window.setTimeout(() => setArrived(NONE_ARRIVED), ARRIVED_MS);
    return () => window.clearTimeout(timer);
  }, [page, list]);

  const apply = (next: string) => {
    setTool(next);
    setDraft(next);
    // The filter clears the open call; a page that follows the newest call goes on with the new list.
    first.refollow();
    setOpen(null);
    // Asking always shows the newest calls, also when a cached answer for this filter is still fresh.
    void store.fetch('ax_logs', { limit: PAGE, offset: 0, ...(next ? { tool: next } : {}), ...(session ? { fromSession: session } : {}), ...(outcome !== 'all' ? { outcome } : {}) }, { force: true }).catch(() => {});
  };
  // Another session starts at its newest calls, with no call open.
  const scope = (next: string | null) => {
    first.refollow();
    setOpen(null);
    nav.setItem(next);
  };
  /** Open another call of the list (a follow-up's origin, an origin's follow-up) and bring it into view. */
  const goTo = (id: number) => {
    setOpen(id);
    const at = source.loaded().find((r) => r.row.id === id);
    if (at) win.scrollToIndex(at.index);
    window.requestAnimationFrame(() => document.getElementById(`call-${id}`)?.scrollIntoView({ block: 'nearest', behavior: 'smooth' }));
  };
  const arrivedWith = useRef(session);
  useEffect(() => {
    if (arrivedWith.current === session) return;
    arrivedWith.current = session;
    setOpen(null);
  }, [session]);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    apply(draft.trim());
  };

  return (
    <PageShell className="page--wide page--fill log-page">
      <PageHero eyebrow="Environment" title="Call log" subtitle="Every MCP call this environment handled for the project: what was called, when, how long it took, how big the answer was and what it saved. Open a call to see what was sent and answered, secrets masked." />

      <div className="stat-strip" aria-label="Call log in numbers">
        <span className="stat"><span className="stat-value num"><CountUp value={count} /></span><span className="stat-label">{state === 'errors' ? 'failed calls' : state === 'saving' ? 'saving calls' : 'calls'}</span></span>
        <span className={`stat${stats.errors ? ' stat--danger' : ''}`} title={`Of the latest ${head.length.toLocaleString(UI_LOCALE)} calls`}><span className="stat-value num">{stats.errors}</span><span className="stat-label">failed of the latest</span></span>
        <span className="stat"><span className="stat-value num">{duration(stats.avgMs)}</span><span className="stat-label">average</span></span>
        <span className="stat"><span className="stat-value num">{duration(stats.p95Ms)}</span><span className="stat-label">95% within</span></span>
        <span className="stat"><span className="stat-value num">{compact(stats.tokens)}</span><span className="stat-label">tokens sent</span></span>
        <span className="stat stat--ok" title="Compared with reading the files themselves"><span className="stat-value num">{compact(stats.saved)}</span><span className="stat-label">tokens saved</span></span>
        {page?.noise && page.noise.average !== null && page.noise.calls > 0 && (
          <span className="stat" data-testid="call-log-noise" title={`Average share of a preflight reply with no relation to the prompt, over ${page.noise.calls.toLocaleString(UI_LOCALE)} measured preflight ${page.noise.calls === 1 ? 'call' : 'calls'} in this filter`}>
            <span className="stat-value num">{percentOf(page.noise.average)}%</span><span className="stat-label">preflight noise</span>
          </span>
        )}
        {query.refreshing && <span className="stat-refresh"><span className="spinner" /> refreshing</span>}
      </div>

      <PageCard
        className="log-card"
        title="MCP call log"
        description={session ? `The calls of one session${tool ? `, only ${tool}` : ''}.` : tool ? `The latest calls of ${tool}.` : 'The latest calls. Open a row to see everything about it.'}
        actions={
          <button type="button" className={`btn btn-secondary btn-sm log-bytool-toggle${byToolOpen ? ' is-on' : ''}`} aria-expanded={byToolOpen} aria-controls="log-bytool" onClick={() => setByToolOpen(!byToolOpen)}>
            <Icon name="list-tree" /> By tool <span className="hint num">{stats.tools.length}</span> <Icon name={byToolOpen ? 'chevron-up' : 'chevron-down'} />
          </button>
        }
      >
        <div className="filter-stack">
          <form className="filter-row" onSubmit={submit} role="search">
            <div className="search-field search-field--grow">
              <Icon name="search" />
              <input type="search" className="search-input" aria-label="Filter by tool" placeholder="Only this tool, for example ax_explore" value={draft} onChange={(e) => setDraft(e.target.value)} />
            </div>
            <button type="submit" className="btn btn-sm">Show</button>
            {tool && <button type="button" className="btn btn-subtle btn-sm" onClick={() => apply('')}>All tools</button>}
            <Segmented label="Result" value={state} options={['all', 'errors', 'saving'] as const} onChange={setState} render={(v) => (v === 'all' ? 'All calls' : v === 'errors' ? 'Only failed' : 'Only saving')} />
          </form>
          {session && (
            <div className="filter-row log-scope" data-testid="call-log-session">
              <span className="chip log-scope-chip" title={session}>
                <SessionLink id={session} className="log-scope-name" />
                <button type="button" className="log-scope-clear" aria-label="Show the calls of every session" onClick={() => scope(null)}><Icon name="close" /></button>
              </span>
              {links.canSession && <button type="button" className="btn btn-subtle btn-sm" onClick={() => links.toSession(session)}>Open session <Icon name="arrow-right" /></button>}
              {links.canVault && <button type="button" className="btn btn-subtle btn-sm" onClick={() => links.toVault(session)}>Its memories <Icon name="arrow-right" /></button>}
            </div>
          )}
        </div>

        {byToolOpen && (
          <div className="log-bytool" id="log-bytool">
            {stats.tools.length === 0 ? <p className="hint">Nothing yet.</p> : (
              <VirtualItems items={stats.tools} what="tools">{(shown) => (<table className="log-tools">
                <thead>
                  <tr>
                    <th scope="col">Tool</th>
                    <th scope="col" className="num">Calls</th>
                    <th scope="col" className="num">Failed</th>
                    <th scope="col" className="num">Avg</th>
                    <th scope="col" className="num">Tokens sent</th>
                    <th scope="col" className="num">Saved</th>
                  </tr>
                </thead>
                <tbody>
                  {shown.map((t) => (
                    <tr key={t.tool} className={tool === t.tool ? 'is-on' : ''}>
                      <td>
                        <button type="button" className="log-tools-name mono" onClick={() => apply(tool === t.tool ? '' : t.tool)} aria-pressed={tool === t.tool} title={tool === t.tool ? 'Show all tools' : `Show only ${t.tool}`}>
                          {t.tool}
                          <span className="log-tools-bar" aria-hidden="true"><span style={{ width: `${Math.round((t.calls / maxCalls) * 100)}%` }} /></span>
                        </button>
                      </td>
                      <td className="num">{t.calls}</td>
                      <td className={`num${t.errors ? ' danger-text' : ''}`}>{t.errors || '–'}</td>
                      <td className="num">{duration(t.avgMs)}</td>
                      <td className="num">{compact(t.tokens)}</td>
                      <td className="num ok-text">{t.saved ? compact(t.saved) : '–'}</td>
                    </tr>
                  ))}
                </tbody>
              </table>)}</VirtualItems>
            )}
          </div>
        )}

        <div className="log-body" data-testid="call-log-body" aria-busy={query.loading || query.refreshing}>
          {query.loading ? <Skeleton lines={8} /> : !page ? (
            <PageEmpty title="The call log could not be read"><span className="hint">{query.result?.text || query.error}</span></PageEmpty>
          ) : noSessions ? (
            <PageEmpty title="This environment does not record the session of a call.">
              <span className="hint">A newer ax keeps the session with every call. Calls made before that stay unlinked.</span>
              <button type="button" className="btn btn-secondary btn-sm" onClick={() => scope(null)}>Show every call</button>
            </PageEmpty>
          ) : count === 0 ? (
            <PageEmpty title={state === 'errors' ? 'No failed calls here.' : state === 'saving' ? 'No call saved tokens.' : session ? 'No calls recorded for this session.' : 'No calls recorded'}>
              {session && state === 'all' && <span className="hint">Calls made before ax kept the session with a call are not linked to it.</span>}
            </PageEmpty>
          ) : (<>
            {held.fresh && (
              <div className="log-newer" role="status">
                <span className="hint">Newer calls arrived. The list stays where it is while you read.</span>
                <button type="button" className="btn btn-subtle btn-sm" onClick={() => { held.follow(); win.scrollToIndex(0, 'start'); }}><Icon name="arrow-up" /> Show newer calls</button>
              </div>
            )}
            <div ref={win.scrollerRef} className={`log-scroll vlist${query.refreshing ? ' log-list--stale' : ''}`} {...virtualAttrs(source, win)}>
              <table className="log-table" data-testid="call-log" aria-rowcount={count + 1}>
                <thead>
                  <tr>
                    <th scope="col" className="log-c-state"><span className="sr-only">Result</span></th>
                    <th scope="col" className="log-c-time">Time</th>
                    <th scope="col" className="log-c-tool">Tool</th>
                    {showSession && <th scope="col" className="log-c-session">Session</th>}
                    <th scope="col" className="log-c-transport">Transport</th>
                    <th scope="col" className="log-c-dur">Duration</th>
                    <th scope="col" className="num log-c-num">Tokens</th>
                    <th scope="col" className="num log-c-num">Chars</th>
                    <th scope="col" className="num log-c-num">Saved</th>
                    <th scope="col" className="num log-c-files">Files avoided</th>
                    <th scope="col" className="log-c-open"><span className="sr-only">Details</span></th>
                  </tr>
                </thead>
                <tbody>
                  <tr ref={win.topRef} className="vlist-spacer" aria-hidden="true" style={{ height: win.before }} />
                  {/* virtual-list: only the rows in view of every call that matches */}
                  {rangeOf(win.start, win.end).map((index) => {
                    const e = source.row(index);
                    if (!e) {
                      return (
                        <tr key={`p${index}`} data-vindex={index} className="log-row log-row--placeholder" aria-rowindex={index + 2} aria-busy="true" style={{ height: win.rowPx }}>
                          <td colSpan={columns}><PlaceholderBar width={placeholderWidth(index)} /></td>
                        </tr>
                      );
                    }
                    const isOpen = open === e.id;
                    const saved = savedBy(e);
                    const prompt = shownPrompt(e);
                    const follows = followUpsLabel(e.followUps);
                    const noise = noiseLabel(e.noiseRatio);
                    return (
                      <Fragment key={e.id}>
                        <tr
                          id={`call-${e.id}`}
                          data-vindex={index}
                          aria-rowindex={index + 2}
                          className={`log-row${isOpen ? ' is-open' : ''}${e.ok ? '' : ' is-failed'}${arrived.has(e.id) ? ' is-arrived' : ''}`}
                          onClick={() => setOpen(isOpen ? null : e.id)}
                        >
                          <td className="log-c-state"><span className="log-dot" data-ok={e.ok} aria-label={e.ok ? 'ok' : 'failed'} /></td>
                          <td className="log-c-time mono" title={new Date(e.at).toLocaleString(UI_LOCALE)}>{clock(e.at)} <span className="hint">{ago(e.at)}</span></td>
                          <td className="log-c-tool mono">
                            {e.tool}
                            {!e.ok && <span className="log-flag log-flag--err">failed</span>}
                            {e.replicaOrigin && <span className="log-flag" title={`Copied from ${e.replicaOrigin}`}>replica</span>}
                            {e.internal && <span className="log-flag" title="Made by an ax part itself; counts in no total">internal</span>}
                            {noise && e.noiseRatio !== null && <span className="log-noise" title="Share of this preflight reply with no relation to the prompt"><Badge icon="pulse" label={noise} tone={noiseTone(e.noiseRatio)} /></span>}
                            {prompt && !prompt.fromOrigin && (
                              <span className="log-prompt" data-testid="call-log-prompt" title={prompt.text}>
                                <Icon name="comment" className="log-prompt-icon" title="Carries the user prompt" />
                                <span className="log-prompt-text">{promptLine(prompt.text)}</span>
                              </span>
                            )}
                            {(e.originCallId !== null || follows) && (
                              <span className="log-links">
                                {e.originCallId !== null && (
                                  <button type="button" className="log-link" data-testid="call-log-origin" title={prompt?.fromOrigin ? `Prompt: ${prompt.text}` : `Open call #${e.originCallId}`} onClick={(ev) => { ev.stopPropagation(); goTo(e.originCallId as number); }}>
                                    <Icon name="reply" /> follow-up of #{e.originCallId}
                                  </button>
                                )}
                                {follows && (
                                  <span className="log-link-group" data-testid="call-log-follow-ups">
                                    {e.followUps.length === 1 ? 'follow-up:' : 'follow-ups:'}
                                    {e.followUps.map((id) => (
                                      <button key={id} type="button" className="log-link" title={`Open call #${id}`} onClick={(ev) => { ev.stopPropagation(); goTo(id); }}>#{id}</button>
                                    ))}
                                  </span>
                                )}
                              </span>
                            )}
                          </td>
                          {showSession && (
                            <td className="log-c-session">
                              {e.sessionId === null ? <span className="hint" title="No session recorded for this call: it was logged before ax kept the session with each call, or its client named no session.">–</span> : e.sessionId === session ? <SessionLink id={e.sessionId} max={28} className="hint" /> : (
                                <SessionLink id={e.sessionId} max={28} className="log-session" action="Only the calls of session" onOpen={() => scope(e.sessionId)} />
                              )}
                            </td>
                          )}
                          <td className="hint">{e.transport || 'mcp'}</td>
                          <td className="log-c-dur">
                            <span className="log-duration" title={duration(e.durationMs)}>
                              <span className="log-bar"><span style={{ width: `${Math.max(3, Math.round(((e.durationMs ?? 0) / maxMs) * 100))}%` }} /></span>
                              <span className="mono">{duration(e.durationMs)}</span>
                            </span>
                          </td>
                          <td className="num">{compact(e.responseTokens)}</td>
                          <td className="num hint">{compact(e.responseChars)}</td>
                          <td className="num ok-text">{saved > 0 ? compact(saved) : <span className="hint">–</span>}</td>
                          <td className="num">{(e.counterfactualFiles ?? 0) > 0 ? e.counterfactualFiles : <span className="hint">–</span>}</td>
                          <td className="log-c-open">
                            <button
                              type="button"
                              className="icon-btn"
                              aria-expanded={isOpen}
                              aria-label={isOpen ? `Hide details of call ${e.id}` : `Show details of call ${e.id}`}
                              onClick={(ev) => { ev.stopPropagation(); setOpen(isOpen ? null : e.id); }}
                            >
                              <Icon name={isOpen ? 'chevron-up' : 'chevron-down'} />
                            </button>
                          </td>
                        </tr>
                        {isOpen && (
                          <tr className="log-detail-row" data-vindex={index}>
                            <td colSpan={columns}>
                              <CallDetail entry={e} showRaw={showRaw} onTool={() => apply(e.tool)} links={links} scoped={e.sessionId === session} onSession={() => scope(e.sessionId)} onCall={goTo} />
                            </td>
                          </tr>
                        )}
                      </Fragment>
                    );
                  })}
                  <tr className="vlist-spacer" aria-hidden="true" style={{ height: win.after }} />
                </tbody>
              </table>
              <RangeError source={source} what="calls" />
            </div>
          </>)}
        </div>
      </PageCard>
    </PageShell>
  );
}

function CallDetail({ entry, showRaw, onTool, links, scoped, onSession, onCall }: {
  entry: LogEntry;
  showRaw: boolean;
  onTool: () => void;
  links: SessionLinks;
  /** The list already shows only this call's session. */
  scoped: boolean;
  onSession: () => void;
  /** Open another call of the list. */
  onCall: (id: number) => void;
}) {
  const session = entry.sessionId;
  return (
    <div className="log-detail">
      <dl className="detail-meta log-detail-meta">
        <dt>Call</dt><dd className="mono">#{entry.id}</dd>
        <dt>When</dt><dd>{new Date(entry.at).toLocaleString(UI_LOCALE)} ({ago(entry.at)})</dd>
        <dt>Result</dt><dd className={entry.ok ? 'ok-text' : 'danger-text'}>{entry.ok ? 'ok' : 'failed'}</dd>
        <dt>Duration</dt><dd>{duration(entry.durationMs)}</dd>
        <dt>Sent</dt><dd>{entry.responseTokens.toLocaleString(UI_LOCALE)} tokens · {entry.responseChars.toLocaleString(UI_LOCALE)} characters</dd>
        <dt>Transport</dt><dd>{entry.transport || 'mcp'}</dd>
        {entry.replicaOrigin && <><dt>From</dt><dd className="mono">{entry.replicaOrigin}</dd></>}
        {session && <><dt>Session</dt><dd><SessionLink id={session} onOpen={links.canSession ? () => links.toSession(session) : null} /></dd></>}
        {entry.originCallId !== null && <><dt>Follow-up of</dt><dd><button type="button" className="log-link" onClick={() => onCall(entry.originCallId as number)}>#{entry.originCallId}</button></dd></>}
        {entry.followUps.length > 0 && <><dt>{entry.followUps.length === 1 ? 'Follow-up' : 'Follow-ups'}</dt><dd className="log-link-group">{entry.followUps.map((id) => <button key={id} type="button" className="log-link" onClick={() => onCall(id)}>#{id}</button>)}</dd></>}
        {entry.noiseRatio !== null && <><dt>Noise</dt><dd>{percentOf(entry.noiseRatio)}% of this preflight reply had no relation to the prompt</dd></>}
      </dl>
      {entry.internal && <p className="hint">An ax part made this call itself, so it counts in no token, cost or savings total.</p>}
      <CallExchange entry={entry} />
      {!entry.internal && <Savings entry={entry} />}
      {session && <CallContext entry={entry} session={session} />}
      <div className="log-detail-actions">
        <button type="button" className="btn btn-subtle btn-sm" onClick={onTool}><Icon name="filter" /> Only {entry.tool}</button>
        {session && !scoped && <button type="button" className="btn btn-subtle btn-sm" onClick={onSession}><Icon name="filter" /> Only this session</button>}
        {session && links.canSession && <button type="button" className="btn btn-subtle btn-sm" onClick={() => links.toSession(session)}><Icon name="comment-discussion" /> Open session</button>}
        {session && links.canVault && <button type="button" className="btn btn-subtle btn-sm" onClick={() => links.toVault(session)}><Icon name="database" /> Memories of this session</button>}
      </div>
      {showRaw && <details className="admin-json detail-raw"><summary>Raw data</summary><JsonTree value={entry} label="Raw data of the call" /></details>}
    </div>
  );
}

/**
 * The agent's context at the moment of this call: what ax had put into the call's session up
 * to and including it, by part, with the part and tool of this call marked.
 */
/** What the caller sent and what ax answered, secrets masked: fetched for the one open call. */
function CallExchange({ entry }: { entry: LogEntry }) {
  const id = entry.id;
  const args = useMemo(() => ({ callId: id }), [id]);
  const query = useQuery('ax_logs', args, { maxAgeMs: 60_000 });
  const call = useMemo(() => (query.result?.isError ? null : logPageFrom({ entries: [fields(query.result?.structuredContent).call] })?.entries[0] ?? null), [query.result]);
  if (query.loading) return <Skeleton lines={2} />;
  const shown = call ?? entry;
  const prompt = shownPrompt(shown);
  if (!prompt && (!call || (!call.requestPreview && !call.responsePreview))) return null;
  const kept = call?.responsePreview ? keptNote(call.responseKeptChars ?? call.responsePreview.length, entry.responseChars, UI_LOCALE) : null;
  return (
    <>
      {prompt && (
        <section className="log-exchange" data-testid="call-log-detail-prompt">
          <h4><Icon name="comment" /> Prompt{prompt.fromOrigin && shown.originCallId !== null ? <span className="hint"> · from call #{shown.originCallId}, which this call follows up</span> : null}</h4>
          <CallText className="log-exchange-code" text={prompt.text} label="The user prompt" />
          <RefLinks text={prompt.text} />
        </section>
      )}
      {call?.requestPreview && <section className="log-exchange"><h4>Sent to ax</h4><CallText className="log-exchange-code" text={call.requestPreview} label="What the caller sent" /></section>}
      {call?.responsePreview && (
        <section className="log-exchange">
          <h4>ax answered{kept ? <span className="hint"> · {kept}</span> : <span className="hint"> · {entry.responseChars.toLocaleString(UI_LOCALE)} chars the agent got</span>}</h4>
          <CallText className="log-exchange-code" text={call.responsePreview} label="What ax answered" />
        </section>
      )}
    </>
  );
}

function CallContext({ entry, session }: { entry: LogEntry; session: string }) {
  const args = useMemo(() => ({ action: 'context', id: session, until: entry.at }), [session, entry.at]);
  const query = useQuery('ax_sessions', args, { maxAgeMs: 60_000 });
  const context = useMemo(() => (query.result?.isError ? null : sessionContextFrom(fields(query.result?.structuredContent).context)), [query.result]);
  if (query.loading) return <Skeleton lines={3} />;
  // An older environment, or a session that left no index rows: nothing to split.
  if (!context) return null;
  return (
    <ContextBreakdown
      breakdown={contextBreakdown(context)}
      title="Context at this call"
      count={`${context.calls} ${context.calls === 1 ? 'call' : 'calls'} in the session so far`}
      totalHint="tokens ax had put into the agent's context, this call included"
      highlight={entry.tool}
      note={context.shortenedCalls > 0 ? `${context.shortenedCalls === 1 ? '1 reply was shortened' : `${context.shortenedCalls} replies were shortened`}; the full size is counted.` : undefined}
    />
  );
}

const fields = (v: unknown): Record<string, unknown> => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Record<string, unknown>) : {});

/** What this one answer saved compared with an agent reading the files itself. */
function Savings({ entry }: { entry: LogEntry }) {
  const saved = savedBy(entry);
  const without = entry.counterfactualTokens ?? (saved > 0 ? entry.responseTokens + saved : null);
  if (!entry.savingsEligible && saved === 0) {
    return <p className="hint log-savings-none">This kind of call does not replace file reads, so it counts no savings.</p>;
  }
  const share = without ? Math.round((saved / without) * 100) : null;
  return (
    <div className="log-savings">
      <div className="log-savings-bar" aria-hidden="true">
        <span className="log-savings-sent" style={{ flexGrow: Math.max(entry.responseTokens, 1) }} />
        <span className="log-savings-saved" style={{ flexGrow: Math.max(saved, 0.0001) }} />
      </div>
      <dl className="detail-meta">
        <dt>Saved</dt><dd className="ok-text">{saved.toLocaleString(UI_LOCALE)} tokens{share !== null ? ` (${share}%)` : ''}</dd>
        {without !== null && <><dt>Without ax</dt><dd>{without.toLocaleString(UI_LOCALE)} tokens to read the files</dd></>}
        {entry.counterfactualFiles !== null && <><dt>Files avoided</dt><dd>{entry.counterfactualFiles}{entry.counterfactualExactFiles !== null ? ` (${entry.counterfactualExactFiles} named exactly)` : ''}</dd></>}
      </dl>
    </div>
  );
}

/** "14:03:27" in local time. */
function clock(at: number): string {
  return new Date(at).toLocaleTimeString(UI_LOCALE, { hour: '2-digit', minute: '2-digit', second: '2-digit' });
}
