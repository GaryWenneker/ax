import { useMemo, useRef, useState, useEffect, type CSSProperties, type RefObject } from 'react';
import { useActiveConnection } from '../activeConnection';
import { callTool } from '../api';
import Badge from '../components/Badge';
import Code from '../components/Code';
import SessionLink from '../components/SessionLink';
import { promptLine } from '../callLinkModel';
import { axisTicks, compact, duration, logPageFrom } from '../logModel';
import { ago } from '../memoryModel';
import type { PageId } from '../pages';
import {
  DAY_MS, METRICS, emojiViolationsFrom, PERIODS, kindLabel, linePath, metricHint, metricLabel, pct, qualityDetailFrom, qualityPageFrom,
  qualityTrendFrom, rowMetric, seriesOf, sortItems, tone, type Metric, type Period, type QualityRow, type QualityTrend,
} from '../preflightQualityModel';
import { useNavigation, usePersistentState, useQuery } from '../store/hooks';
import { useSessionLinks } from '../useSessionLinks';
import Blade from '../ui/Blade';
import { Segmented } from '../ui/Controls';
import Icon from '../ui/Icon';
import { PageCard, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';
import { PlaceholderBar, RangeError, VirtualItems, placeholderWidth, useRangeSource, useVirtualWindow, virtualAttrs } from '../ui/VirtualList';
import { rangeOf } from '../virtualModel';
import { UI_LOCALE } from '../locale';
import '../styles/pages/preflightQuality.css';

/** Calls per read: the window of the list fetched at a time. */
const PAGE = 100;
const ROW_PX = 44;
const BADGE_TONE = { ok: 'ok', warn: 'warn', danger: 'danger', none: 'muted' } as const;

/** The start of the day a time falls in, rounded so the cached arguments stay the same all day. */
function sinceOf(period: Period, now = Date.now()): number {
  return Math.floor(now / DAY_MS) * DAY_MS - (period - 1) * DAY_MS;
}

/**
 * Preflight quality: per ax_preflight call, how much of what it injected the
 * agent used in the same turn, how much was noise, and what the agent had to
 * fetch itself. A trend over days or weeks, then every call of the period as a
 * virtual list; a row opens the call in a blade. The address can name a call
 * ("#/activity/preflight-quality/<call id>").
 */
export function PreflightQualityPage({ pages }: { pages: readonly PageId[] }) {
  const nav = useNavigation();
  const connection = useActiveConnection();
  const [period, setPeriod] = usePersistentState<Period>('pq:period', 30);
  const [bucket, setBucket] = usePersistentState<'day' | 'week'>('pq:bucket', 'day');
  const [byAgent, setByAgent] = usePersistentState('pq:by-agent', true);
  const [metric, setMetric] = usePersistentState<Metric>('pq:metric', 'relevance');
  const since = sinceOf(period);
  const trendArgs = useMemo(() => ({ quality: { since, trend: bucket, byAgent } }), [since, bucket, byAgent]);
  const trendQuery = useQuery('ax_logs', trendArgs, { maxAgeMs: 30_000, refreshMs: 60_000 });
  const trend = useMemo(() => qualityTrendFrom(trendQuery.result?.structuredContent), [trendQuery.result]);

  // The list: every preflight call of the period. The first window comes with the total,
  // and is pinned to its newest call so new calls do not move the rows while you scroll.
  const listArgs = useMemo(() => ({ quality: { since, offset: 0, limit: PAGE } }), [since]);
  const first = useQuery('ax_logs', listArgs, { maxAgeMs: 30_000 });
  const page = useMemo(() => qualityPageFrom(first.result?.structuredContent), [first.result]);
  const pin = page && page.entries.length > 0 ? page.entries[0]!.id + 1 : null;
  const key = `${since}|${pin ?? ''}`;
  const seed = useMemo(() => (page ? { key, rows: page.entries, total: page.total } : null), [page, key]);
  const source = useRangeSource<QualityRow>({
    key,
    resetKey: String(since),
    pageSize: PAGE,
    seed,
    enabled: page !== null,
    load: async (offset, limit) => {
      const result = await callTool(connection.id, 'ax_logs', { quality: { since, offset, limit, ...(pin ? { before: pin } : {}) } });
      const next = result.isError ? null : qualityPageFrom(result.structuredContent);
      if (!next) throw new Error(result.text || 'The environment refused the call');
      return { rows: next.entries, total: next.total };
    },
  });
  const count = source.total ?? page?.total ?? 0;
  const win = useVirtualWindow({ count, estimate: ROW_PX, measure: 'rows', onRange: source.request, resetKey: String(since) });
  const open = nav.item ? Number(nav.item) : null;
  const overall = trend?.overall;

  return (
    <PageShell className="page--wide page--fill pq-page">
      <PageHero eyebrow="Environment" title="Preflight quality" subtitle="How good the context of each ax_preflight call was: what the agent used of it in the same turn, what was noise, and what it had to fetch itself." />

      <div className="stat-strip" aria-label="Preflight quality in numbers" data-testid="pq-stats">
        <span className="stat"><span className="stat-value num">{overall ? overall.calls.toLocaleString(UI_LOCALE) : '–'}</span><span className="stat-label">preflight calls</span></span>
        {METRICS.map((m) => {
          const v = overall ? (m === 'relevance' ? overall.relevance : m === 'noise' ? overall.noise : overall.missing) : null;
          const t = tone(m, v);
          return (
            <span key={m} className={`stat${t === 'danger' ? ' stat--danger' : t === 'ok' ? ' stat--ok' : ''}`} title={metricHint(m)} data-testid={`pq-avg-${m}`}>
              <span className="stat-value num">{pct(v)}</span><span className="stat-label">{metricLabel(m).toLowerCase()}</span>
            </span>
          );
        })}
        <span className="stat"><span className="stat-value num">{overall?.tokens != null ? compact(overall.tokens) : '–'}</span><span className="stat-label">tokens per call</span></span>
        <span className="stat"><span className="stat-value num">{duration(overall?.durationMs ?? null)}</span><span className="stat-label">average</span></span>
        {trendQuery.refreshing && <span className="stat-refresh"><span className="spinner" /> refreshing</span>}
      </div>

      <PageCard
        className="pq-trend-card"
        title="Trend"
        description={`${metricHint(metric)}${overall && overall.partialCalls > 0 ? ` ${overall.partialCalls.toLocaleString(UI_LOCALE)} older calls were scored from the first 4 KB the log kept.` : ''}`}
        actions={
          <div className="pq-controls">
            <Segmented label="Metric" value={metric} options={METRICS} onChange={setMetric} render={metricLabel} />
            <Segmented label="Slice" value={bucket} options={['day', 'week'] as const} onChange={setBucket} render={(v) => (v === 'day' ? 'Daily' : 'Weekly')} />
            <Segmented label="Period" value={String(period) as `${Period}`} options={PERIODS.map(String) as `${Period}`[]} onChange={(v) => setPeriod(Number(v) as Period)} render={(v) => `${v} days`} />
            <Segmented label="Series" value={byAgent ? 'agent' : 'all'} options={['agent', 'all'] as const} onChange={(v) => setByAgent(v === 'agent')} render={(v) => (v === 'agent' ? 'By agent' : 'All')} />
          </div>
        }
      >
        {trendQuery.loading && !trend ? <Skeleton lines={5} /> : !trend ? (
          <PageEmpty title="The trend could not be read"><span className="hint">{trendQuery.result?.text || trendQuery.error || 'This environment has no preflight quality: a newer ax adds it to ax_logs.'}</span></PageEmpty>
        ) : trend.trend.length === 0 ? (
          <PageEmpty title="No preflight calls in this period" />
        ) : <TrendChart key={`${metric}|${trend.bucket}`} trend={trend} metric={metric} />}
      </PageCard>

      <EmojiViolationsCard since={since} pages={pages} />

      <PageCard className="pq-list-card" title="Preflight calls" description="Newest first. Open a call to see each injected item marked used or unused, and what the agent fetched later that preflight did not give.">
        <div className="pq-body" data-testid="pq-body">
          {first.loading && !page ? <Skeleton lines={8} /> : !page ? (
            <PageEmpty title="The preflight calls could not be read"><span className="hint">{first.result?.text || first.error}</span></PageEmpty>
          ) : count === 0 ? <PageEmpty title="No preflight calls in this period" /> : (
            <div ref={win.scrollerRef} className="log-scroll pq-scroll vlist" {...virtualAttrs(source, win)}>
              <table className="log-table pq-table" data-testid="pq-list" aria-rowcount={count + 1}>
                <thead>
                  <tr>
                    <th scope="col">Time</th>
                    <th scope="col">Agent</th>
                    <th scope="col">Prompt</th>
                    <th scope="col" className="num" title={metricHint('relevance')}>Relevance</th>
                    <th scope="col" className="num" title={metricHint('noise')}>Noise</th>
                    <th scope="col" className="num" title={metricHint('missing')}>Missing</th>
                    <th scope="col" className="num">Tokens</th>
                    <th scope="col" className="num">Time taken</th>
                  </tr>
                </thead>
                <tbody>
                  <tr ref={win.topRef} className="vlist-spacer" aria-hidden="true" style={{ height: win.before }} />
                  {/* virtual-list: only the preflight calls in view */}
                  {rangeOf(win.start, win.end).map((index) => {
                    const r = source.row(index);
                    if (!r) {
                      return (
                        <tr key={`p${index}`} data-vindex={index} className="log-row log-row--placeholder pq-row" aria-rowindex={index + 2} aria-busy="true" style={{ height: win.rowPx }}>
                          <td colSpan={8}><PlaceholderBar width={placeholderWidth(index)} /></td>
                        </tr>
                      );
                    }
                    return (
                      <tr key={r.id} data-vindex={index} aria-rowindex={index + 2} className={`log-row pq-row${open === r.id ? ' is-open' : ''}`} data-testid="pq-row"
                        tabIndex={0} onClick={() => nav.setItem(String(r.id))} onKeyDown={(e) => { if (e.key === 'Enter') nav.setItem(String(r.id)); }}>
                        <td className="mono pq-c-time" title={new Date(r.at).toLocaleString(UI_LOCALE)}>{new Date(r.at).toLocaleString(UI_LOCALE, { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' })}</td>
                        <td><span className="chip">{r.agent}</span></td>
                        <td className="pq-c-prompt" title={r.prompt ?? undefined}>{r.prompt ? promptLine(r.prompt, 90) : <span className="hint">no prompt kept</span>}{r.partial && <span className="log-flag" title="Scored from the first 4 KB the log kept: this call was logged before ax stored what preflight injected">partial</span>}</td>
                        {METRICS.map((m) => (
                          <td key={m} className="num"><Score metric={m} value={rowMetric(r, m)} /></td>
                        ))}
                        <td className="num">{compact(r.tokens)}</td>
                        <td className="num mono">{duration(r.durationMs)}</td>
                      </tr>
                    );
                  })}
                  <tr className="vlist-spacer" aria-hidden="true" style={{ height: win.after }} />
                </tbody>
              </table>
              <RangeError source={source} what="preflight calls" />
            </div>
          )}
        </div>
      </PageCard>
      {open !== null && Number.isFinite(open) && <CallBlade id={open} pages={pages} onClose={() => nav.setItem(null)} />}
    </PageShell>
  );
}

/** Answers that broke the emoji rule (Settings › Chat style) in the period: per agent, then the latest. */
function EmojiViolationsCard({ since, pages }: { since: number; pages: readonly PageId[] }) {
  const links = useSessionLinks(pages);
  const args = useMemo(() => ({ quality: { violations: 'emoji', since, limit: 50 } }), [since]);
  const q = useQuery('ax_logs', args, { maxAgeMs: 30_000, refreshMs: 60_000 });
  const data = useMemo(() => (q.result?.isError ? null : emojiViolationsFrom(q.result?.structuredContent)), [q.result]);
  return (
    <PageCard className="pq-violations-card" title="Rule violations: emoji" description="Answers with an emoji the chat style does not allow. Per agent: turns with a violation, and the violations counted." >
      <div data-testid="pq-violations">
        {q.loading && !q.result ? <Skeleton lines={3} /> : !data ? (
          <p className="hint" data-testid="pq-violations-unavailable">Emoji violations could not be read from this environment.</p>
        ) : data.total === 0 && data.entries.length === 0 ? (
          <p className="hint" data-testid="pq-violations-empty">No emoji violations in this period.</p>
        ) : (
          <>
            <div className="stat-strip pq-violation-agents" aria-label="Emoji violations per agent">
              {/* fixed-list: one stat per agent */}
              {data.agents.map((a) => (
                <span key={a.agent} className="stat stat--danger" data-testid="pq-violation-agent">
                  <span className="stat-value num">{a.violations.toLocaleString(UI_LOCALE)}</span>
                  <span className="stat-label"><span className="chip">{a.agent}</span> {a.violations === 1 ? 'violation' : 'violations'} in {a.turns.toLocaleString(UI_LOCALE)} {a.turns === 1 ? 'turn' : 'turns'}</span>
                </span>
              ))}
            </div>
            <VirtualItems items={data.entries} what="violations">{(shown) => (
              <table className="log-table pq-violations">
                <thead><tr><th scope="col">Time</th><th scope="col">Agent</th><th scope="col" className="num">Violations</th><th scope="col">Sample</th><th scope="col">Session / turn</th></tr></thead>
                <tbody>
                  {shown.map((e) => (
                    <tr key={e.id} className="log-row" data-testid="pq-violation">
                      <td className="mono pq-c-time" title={new Date(e.at).toLocaleString(UI_LOCALE)}>{new Date(e.at).toLocaleString(UI_LOCALE, { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' })}</td>
                      <td><span className="chip">{e.agent}</span></td>
                      <td className="num" title={`${e.emoji} emoji in the answer`}>{e.violations}</td>
                      <td className="pq-c-prompt" title={e.sample}>{e.sample ? promptLine(e.sample, 90) : <span className="hint">no sample kept</span>}</td>
                      <td className="pq-c-session">
                        {e.sessionId ? <SessionLink id={e.sessionId} onOpen={links.canSession ? () => links.toSession(e.sessionId as string) : null} /> : <span className="hint">no session</span>}
                        {e.turnId && <span className="hint mono" title={e.turnId}> · turn {e.turnId}</span>}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}</VirtualItems>
          </>
        )}
      </div>
    </PageCard>
  );
}

function Score({ metric, value }: { metric: Metric; value: number | null }) {
  const t = tone(metric, value);
  return <span className={`pq-score pq-score--${t}`}>{pct(value)}</span>;
}

/** The size of an element in CSS pixels, following resizes. */
function useSize<T extends HTMLElement>(): [RefObject<T>, { w: number; h: number }] {
  const ref = useRef<T>(null);
  const [size, setSize] = useState({ w: 640, h: 200 });
  useEffect(() => {
    const el = ref.current;
    if (!el || typeof ResizeObserver === 'undefined') return undefined;
    const observer = new ResizeObserver(([entry]) => {
      if (!entry) return;
      const { width, height } = entry.contentRect;
      setSize((old) => (Math.abs(old.w - width) < 1 && Math.abs(old.h - height) < 1 ? old : { w: Math.max(240, width), h: Math.max(140, height) }));
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);
  return [ref, size];
}

const PAD = { left: 40, right: 16, top: 10, bottom: 24 };

/** One line per agent (or one for all) of one metric, 0 to 100%, per day or week. */
function TrendChart({ trend, metric }: { trend: QualityTrend; metric: Metric }) {
  const [hover, setHover] = useState<number | null>(null);
  const [box, size] = useSize<HTMLDivElement>();
  const { starts, series } = useMemo(() => seriesOf(trend.trend, metric), [trend, metric]);
  const W = size.w;
  const H = size.h;
  const plotW = W - PAD.left - PAD.right;
  const plotH = H - PAD.top - PAD.bottom;
  const slot = plotW / Math.max(1, starts.length);
  const x = (i: number) => PAD.left + i * slot + slot / 2;
  const y = (v: number) => PAD.top + plotH - v * plotH;
  const label = (ms: number) => new Date(ms).toLocaleDateString(UI_LOCALE, { day: 'numeric', month: 'short', timeZone: 'UTC' });
  const xCount = Math.max(2, Math.min(7, Math.floor(plotW / 90)));
  const xTicks = [...new Set(Array.from({ length: Math.min(xCount, starts.length) }, (_, k) => Math.round((k * (starts.length - 1)) / Math.max(1, Math.min(xCount, starts.length) - 1))))];
  const ticks = axisTicks(1, 4).filter((t) => t <= 1);
  return (
    <figure className="usage-chart pq-chart" data-testid="pq-trend">
      <div className="usage-chart-legend hint">
        {/* fixed-list: one legend entry per agent */}
        {series.map((s, i) => <span key={s.name}><span className={`pq-swatch pq-series-${i % 6}`} /> {s.name}</span>)}
        <span className="usage-chart-legend-note">{metricLabel(metric).toLowerCase()} per {trend.bucket}</span>
      </div>
      <div className="usage-chart-plot" ref={box} onMouseLeave={() => setHover(null)}>
        <svg width={W} height={H} viewBox={`0 0 ${W} ${H}`} role="img" aria-label={`${metricLabel(metric)} per ${trend.bucket}${series.length > 1 ? ' by agent' : ''}`}>
          {[0, ...ticks].map((t) => (
            <g key={t}>
              <line className="usage-grid-line" x1={PAD.left} x2={W - PAD.right} y1={y(t)} y2={y(t)} />
              <text className="usage-axis" x={PAD.left - 6} y={y(t) + 3} textAnchor="end">{Math.round(t * 100)}%</text>
            </g>
          ))}
          {series.map((s, i) => (
            <g key={s.name} className={`pq-series-${i % 6}`}>
              <path className="pq-line chart-draw" d={linePath(s.points.map((p) => p.value), x, y)} pathLength={1} style={{ animationDelay: `${i * 120}ms` }} />
              {s.points.map((p, k) => (p.value === null ? null : <circle key={k} className="pq-dot" style={{ '--i': k } as CSSProperties} cx={x(k)} cy={y(p.value)} r={hover === k ? 4 : 2.5} />))}
            </g>
          ))}
          {starts.map((start, k) => (
            <rect key={start} className="usage-bar-hit" x={PAD.left + k * slot} width={slot} y={PAD.top} height={plotH} tabIndex={0}
              aria-label={`${label(start)}: ${series.map((s) => `${s.name} ${pct(s.points[k]?.value ?? null)}`).join(', ')}`}
              onMouseEnter={() => setHover(k)} onFocus={() => setHover(k)} onBlur={() => setHover(null)} />
          ))}
          <line className="usage-axis-line" x1={PAD.left} x2={W - PAD.right} y1={PAD.top + plotH} y2={PAD.top + plotH} />
          {xTicks.map((k) => {
            const s = starts[k];
            return s === undefined ? null : <text key={k} className="usage-axis" x={x(k)} y={H - 6} textAnchor="middle">{label(s)}</text>;
          })}
        </svg>
        {hover !== null && starts[hover] !== undefined && (
          <div className={`usage-tip${x(hover) > W * 0.66 ? ' usage-tip--left' : ''}`} style={{ left: x(hover) }} role="status">
            <strong>{trend.bucket === 'week' ? `Week of ${label(starts[hover]!)}` : label(starts[hover]!)}</strong>
            {/* fixed-list: one line per agent */}
            {series.map((s, i) => (
              <span key={s.name}><span className={`pq-swatch pq-series-${i % 6}`} /> {s.name}: {pct(s.points[hover]?.value ?? null)} <span className="hint">({s.points[hover]?.calls ?? 0} calls)</span></span>
            ))}
          </div>
        )}
      </div>
    </figure>
  );
}

/** One preflight call: its scores, every injected item used or not, and the fetches it missed. */
function CallBlade({ id, pages, onClose }: { id: number; pages: readonly PageId[]; onClose: () => void }) {
  const links = useSessionLinks(pages);
  const nav = useNavigation();
  const q = useQuery('ax_logs', { quality: { callId: id } }, { maxAgeMs: 30_000 });
  const call = useMemo(() => qualityDetailFrom(q.result?.structuredContent), [q.result]);
  const raw = useQuery('ax_logs', { callId: id }, { maxAgeMs: 60_000 });
  const reply = useMemo(() => (raw.result?.isError ? null : logPageFrom({ entries: [((raw.result?.structuredContent ?? {}) as Record<string, unknown>).call] })?.entries[0] ?? null), [raw.result]);
  const items = useMemo(() => (call ? sortItems(call.injected) : []), [call]);
  const used = items.filter((i) => i.scored && i.used);
  const unused = items.filter((i) => i.scored && !i.used);
  const meta = items.filter((i) => !i.scored);
  return (
    <Blade title={`Preflight call #${id}`} {...(call ? { subtitle: `${new Date(call.at).toLocaleString(UI_LOCALE)} · ${ago(call.at)} · ${call.agent}` } : {})} onClose={onClose} width="lg" testId="pq-blade"
      {...(call ? { meta: (
        <>
          {METRICS.map((m) => <Badge key={m} icon={m === 'relevance' ? 'check' : m === 'noise' ? 'pulse' : 'search'} label={`${metricLabel(m)} ${pct(rowMetric(call, m))}`} tone={BADGE_TONE[tone(m, rowMetric(call, m))]} />)}
          {call.partial && <Badge icon="warning" label="Scored from the first 4 KB" tone="warn" />}
        </>
      ) } : {})}>
      {q.loading && !call ? <Skeleton lines={8} /> : !call ? (
        <PageEmpty title="This call could not be read"><span className="hint">{q.result?.text || q.error}</span></PageEmpty>
      ) : (
        <div className="drawer-view pq-detail">
          <dl className="detail-meta">
            <dt>Prompt</dt><dd>{call.prompt ?? <span className="hint">not kept</span>}</dd>
            <dt>Injected</dt><dd>{call.tokens.toLocaleString(UI_LOCALE)} tokens · {call.chars.toLocaleString(UI_LOCALE)} characters · {call.items} items · {duration(call.durationMs)}</dd>
            <dt>Used</dt><dd>{call.usedItems} of {call.items} items ({pct(call.relevance)})</dd>
            <dt>Noise</dt><dd>{call.noiseChars.toLocaleString(UI_LOCALE)} characters unused or sent twice ({pct(call.noise)}){call.duplicateChars > 0 ? `, of which ${call.duplicateChars.toLocaleString(UI_LOCALE)} duplicates` : ''}{call.gateNoise !== null ? ` · relevance gate: ${pct(call.gateNoise)} unrelated to the prompt` : ''}</dd>
            <dt>Missing</dt><dd>{call.missing} {call.missing === 1 ? 'fetch' : 'fetches'} preflight could have given ({call.missingTokens.toLocaleString(UI_LOCALE)} tokens)</dd>
            <dt>Turn</dt>
            <dd>
              {call.turn ? <>Turn {call.turn.seq}{call.turn.prompt ? `: ${promptLine(call.turn.prompt, 80)}` : ''} · </> : null}
              {call.turnCalls} later {call.turnCalls === 1 ? 'call' : 'calls'}{call.nextPreflight !== null ? `, until preflight #${call.nextPreflight}` : ', no later preflight yet'}
            </dd>
            {call.sessionId && <><dt>Session</dt><dd><SessionLink id={call.sessionId} onOpen={links.canSession ? () => links.toSession(call.sessionId as string) : null} /></dd></>}
          </dl>
          <div className="log-detail-actions">
            {call.sessionId && links.canLog && <button type="button" className="btn btn-subtle btn-sm" data-testid="pq-turn-calls" onClick={() => links.toLog(call.sessionId as string)}><Icon name="output" /> Calls of this session</button>}
            {call.turn?.memoryId && links.canVault && <button type="button" className="btn btn-subtle btn-sm" onClick={() => links.toMemory(call.turn!.memoryId as string)}><Icon name="history" /> Open turn</button>}
            {call.sessionId && links.canSession && <button type="button" className="btn btn-subtle btn-sm" onClick={() => links.toSession(call.sessionId as string)}><Icon name="comment-discussion" /> Open session</button>}
            {call.nextPreflight !== null && <button type="button" className="btn btn-subtle btn-sm" onClick={() => nav.setItem(String(call.nextPreflight))}><Icon name="arrow-right" /> Next preflight</button>}
          </div>

          <section className="pq-section" data-testid="pq-missing">
            <h4><Icon name="search" /> Fetched later, not given ({call.missingFetches.length})</h4>
            {call.missingFetches.length === 0 ? <p className="hint">The agent fetched nothing preflight could have given.</p> : (
              <VirtualItems items={call.missingFetches} what="fetches">{(shown) => (
                <ul className="pq-items">
                  {shown.map((m) => (
                    <li key={`${m.callId}-${m.tool}`} className="pq-item pq-item--missing">
                      <span className="mono pq-item-kind">{m.tool}</span>
                      <span className="pq-item-id mono" title={m.target}>{m.target}</span>
                      <span className="hint num">{compact(m.tokens)} tokens · call #{m.callId}</span>
                    </li>
                  ))}
                </ul>
              )}</VirtualItems>
            )}
          </section>

          <section className="pq-section" data-testid="pq-injected">
            <h4><Icon name="list-tree" /> Injected ({used.length} used, {unused.length} unused{meta.length ? `, ${meta.length} protocol` : ''})</h4>
            <VirtualItems items={items} what="items">{(shown) => (
              <ul className="pq-items">
                {shown.map((it, i) => (
                  <li key={`${it.kind}:${it.id}:${i}`} className={`pq-item${it.used ? ' is-used' : it.scored ? ' is-unused' : ' is-meta'}`} data-testid="pq-item" data-used={it.used}>
                    <span className="pq-item-state" aria-label={it.used ? 'used' : it.scored ? 'unused' : 'protocol'}><Icon name={it.used ? 'check' : it.scored ? 'circle-slash' : 'dash'} /></span>
                    <span className="pq-item-kind">{kindLabel(it.kind)}</span>
                    <span className="pq-item-id mono" title={it.files.join(', ') || it.id}>{it.id}</span>
                    <span className="hint">
                      {it.used ? `${it.how}${it.byCall !== null ? ` by call #${it.byCall}` : ''}` : it.scored ? 'unused' : 'not scored'}
                      {it.duplicate && <span className="log-flag" title="Sent twice in this reply, or a body the previous preflight of the session already sent">duplicate</span>}
                    </span>
                    <span className="hint num">{compact(it.chars)} chars</span>
                  </li>
                ))}
              </ul>
            )}</VirtualItems>
          </section>

          {reply?.responsePreview && (
            <section className="pq-section">
              <h4><Icon name="file-code" /> What preflight sent <span className="hint">· the first {compact(reply.responsePreview.length)} of {compact(call.chars)} characters, kept by the call log</span></h4>
              <Code text={reply.responsePreview} language="markdown" className="pq-reply" />
            </section>
          )}
        </div>
      )}
    </Blade>
  );
}
