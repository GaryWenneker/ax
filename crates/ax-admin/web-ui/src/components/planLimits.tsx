import { compact } from '../logModel';
import { UI_LOCALE } from '../locale.ts';
import {
  LIMIT_RANGES, cacheReadShare, limitRangeLabel, limitRangeWords, limitTone, pctLabel, quotaName, sparkline, threadTitle, vendorName, vendorPlanName,
  type Client, type Compare, type LimitRange, type LimitWindow, type PlanLimits, type Threads, type VendorPlan,
} from '../planLimitsModel';
import Code from './Code';
import { Segmented } from '../ui/Controls';
import Icon from '../ui/Icon';
import { PageCard, PageEmpty, Skeleton } from '../ui/Layout';
import { VirtualItems } from '../ui/VirtualList';

const DAY = 86_400_000;
const RANGE_MS: Record<LimitRange, number> = { '7d': 7 * DAY, '30d': 30 * DAY, '90d': 90 * DAY };

/** "Wed 15:00", or "15:00" today. */
function resetLabel(ms: number): string {
  const d = new Date(ms);
  const today = d.toDateString() === new Date().toDateString();
  return today
    ? d.toLocaleTimeString(UI_LOCALE, { hour: '2-digit', minute: '2-digit' })
    : d.toLocaleString(UI_LOCALE, { weekday: 'short', day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
}

function ago(ms: number): string {
  const min = Math.round((Date.now() - ms) / 60_000);
  if (min < 1) return 'just now';
  if (min < 60) return `${min} min ago`;
  const h = Math.round(min / 60);
  return h < 48 ? `${h} h ago` : `${Math.round(h / 24)} days ago`;
}

function Sparkline({ window: w, range }: { window: LimitWindow; range: LimitRange }) {
  const to = Date.now();
  const from = to - RANGE_MS[range];
  const W = 400;
  const H = 48;
  const s = sparkline(w.history, w.resets, from, to, W, H);
  return (
    <svg className="limit-spark" viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" role="img"
      aria-label={`${w.label} over ${limitRangeWords(range)}: ${w.history.length} readings, ${w.resets.length} ${w.resets.length === 1 ? 'reset' : 'resets'}`}>
      <line className="limit-spark-grid" x1="0" x2={W} y1={H * 0.1} y2={H * 0.1} />
      {s.markers.map((x) => <line key={x} className="limit-spark-reset" x1={x} x2={x} y1="0" y2={H}><title>Reset</title></line>)}
      {s.path && <path className="limit-spark-line" d={s.path} />}
    </svg>
  );
}

/** A vendor's quotas, such as Copilot's premium requests, one bar each. */
function VendorRows({ vendor }: { vendor: VendorPlan }) {
  return (
    <>
      <h4 className="limit-vendor">{vendorName(vendor.vendor)}{vendor.plan && <span className="hint"> {vendorPlanName(vendor.plan)}</span>}</h4>
      <ul className="limit-list" aria-label={`${vendorName(vendor.vendor)} quotas`}>
        {/* fixed-list: a vendor's quotas, at most a handful */}
        {vendor.quotas.map((q) => {
          const tone = q.usedPercentage === null ? 'ok' : limitTone(q.usedPercentage);
          return (
            <li key={q.quota} className={`limit-row limit-row--${tone}`} data-window={q.quota}>
              <span className="limit-name">{quotaName(q.quota)}</span>
              <span className="limit-pct num">{q.unlimited ? '∞' : q.usedPercentage === null ? '–' : pctLabel(q.usedPercentage)}</span>
              <span className="limit-bar" aria-hidden="true"><span style={{ width: `${q.unlimited ? 0 : Math.min(100, Math.max(0, q.usedPercentage ?? 0))}%` }} /></span>
              <span className="limit-reset hint">
                {q.unlimited ? 'unlimited on this plan' : q.entitlement === 0 ? 'not in this plan'
                  : q.entitlement !== null && q.remaining !== null ? `${Math.round(q.remaining).toLocaleString(UI_LOCALE)} of ${Math.round(q.entitlement).toLocaleString(UI_LOCALE)} left` : ''}
                {q.resetsAt !== null && !q.unlimited && q.entitlement !== 0 ? `${q.entitlement !== null ? ', ' : ''}resets ${resetLabel(q.resetsAt)}` : ''}
              </span>
              <span className="limit-when hint">read {ago(vendor.capturedAt)}</span>
            </li>
          );
        })}
      </ul>
    </>
  );
}

function StatuslineHint({ limits }: { limits: PlanLimits | null }) {
  const state = limits?.statusline.state ?? 'unknown';
  if (state === 'ax') return <p className="hint">The status line runs ax; readings arrive after Claude Code's next response.</p>;
  return (
    <div className="limit-setup">
      <p className="hint">
        {state === 'opted-out'
          ? 'The status line is turned off. Turn it on with:'
          : 'Claude Code sends its plan limits to the status line command after each response. Let it run ax:'}
      </p>
      <Code text="ax statusline install" language="bash" />
      {state === 'other' && limits?.statusline.command && (
        <p className="hint">Your status line <code>{limits.statusline.command}</code> keeps running first, and its output stays.</p>
      )}
    </div>
  );
}

/** The windows Claude Code reported, with history and reset markers. */
export function PlanLimitsCard({ limits, loading, unsupported, range, onRange, className, clients }: {
  limits: PlanLimits | null; loading: boolean; unsupported: boolean; range: LimitRange; onRange: (r: LimitRange) => void; className: string;
  /** The agents seen on this machine; empty when none is known yet. */
  clients: ReadonlySet<Client>;
}) {
  // Claude's sign-in and status line are named only where Claude runs, or
  // while no agent is known yet.
  const claude = clients.has('claude') || clients.size === 0;
  const copilot = clients.has('copilot') || clients.size === 0;
  const sources = [claude && 'Claude (with your Claude Code sign-in)', copilot && 'GitHub Copilot (with your gh sign-in)'].filter(Boolean).join(' and ');
  return (
    <PageCard
      title="Plan limits"
      description="Share of each plan limit used, as the vendor reports it."
      className={className}
      actions={<Segmented label="Limits history" value={range} options={LIMIT_RANGES} render={limitRangeLabel} onChange={onRange} />}
    >
      <div className="card-body usage-scroll">
        {loading ? <Skeleton lines={3} /> : unsupported ? (
          <PageEmpty title="This ax records no plan limits"><span className="hint">Update ax to see your plan's limits here.</span></PageEmpty>
        ) : !limits || (limits.windows.length === 0 && limits.vendors.length === 0) ? (
          <div className="limit-empty">
            <p><strong>No readings yet.</strong> <span className="hint">{sources
              ? `While it runs, ax asks ${sources} every 10 minutes.`
              : 'ax reads plan limits from Claude and GitHub Copilot; this machine runs neither.'}</span></p>
            {claude && <StatuslineHint limits={limits} />}
          </div>
        ) : (
          <>
            {limits.windows.length > 0 && <h4 className="limit-vendor">Claude</h4>}
            <ul className="limit-list" aria-label="Plan limits">
              {/* fixed-list: the plan's limit windows, at most a handful (5h, week, per-model week) */}
              {limits.windows.map((w) => {
                const tone = limitTone(w.usedPercentage);
                return (
                  <li key={w.window} className={`limit-row limit-row--${tone}`} data-window={w.window}>
                    <span className="limit-name">{w.label}</span>
                    <span className="limit-pct num">{pctLabel(w.usedPercentage)}</span>
                    <span className="limit-bar" aria-hidden="true"><span style={{ width: `${Math.min(100, Math.max(0, w.usedPercentage))}%` }} /></span>
                    <span className="limit-reset hint">
                      {w.resetsAt === null ? 'no reset time sent' : w.resetPassed ? `reset ${resetLabel(w.resetsAt)}; waiting for a new reading` : `resets ${resetLabel(w.resetsAt)}`}
                    </span>
                    <Sparkline window={w} range={range} />
                    <span className="limit-when hint">read {ago(w.capturedAt)}{w.source === 'claude-api' ? ' from Claude' : w.model ? ` · ${w.model}` : ''}</span>
                  </li>
                );
              })}
            </ul>
            {limits.vendors.map((v) => <VendorRows key={v.vendor} vendor={v} />)}
            {limits.windows.length > 0 && <p className="hint">
              {limits.snapshots.toLocaleString(UI_LOCALE)} {limits.snapshots === 1 ? 'reading' : 'readings'} in {limitRangeWords(range)}. Dashed lines are resets. Claude Code only sends the windows your plan has
              {limits.windows.some((w) => w.window === 'five_hour') ? '' : '; it sent no 5-hour window'}.
            </p>}
          </>
        )}
      </div>
    </PageCard>
  );
}

/** "According to Claude" next to "According to ax" for the same week, and why they differ. */
export function ClaudeVsAxCard({ compare, loading, className }: { compare: Compare | null; loading: boolean; className: string }) {
  const ax = compare?.ax;
  const share = ax ? cacheReadShare(ax) : 0;
  return (
    <PageCard
      title="Claude vs ax"
      description={compare?.basis === 'claude-week'
        ? `Claude's current week, ${new Date(compare.from).toLocaleString(UI_LOCALE, { weekday: 'short', day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' })} until now.`
        : 'The last 7 days: no week reading from Claude yet.'}
      className={className}
    >
      <div className="card-body usage-scroll">
        {loading ? <Skeleton lines={4} /> : !compare || !ax ? <PageEmpty title="Nothing to compare" /> : (
          <>
            <div className="compare-stats">
              <div className="compare-stat">
                <span className="compare-kicker">According to Claude</span>
                <strong className="num">{compare.claude ? pctLabel(compare.claude.usedPercentage) : '–'}</strong>
                <span className="hint">{compare.claude ? `of the week limit${compare.claude.resetsAt !== null ? `, resets ${resetLabel(compare.claude.resetsAt)}` : ''}` : 'no reading yet'}</span>
              </div>
              <div className="compare-stat">
                <span className="compare-kicker">According to ax</span>
                <strong className="num">{compact(ax.tokensWithoutCacheRead)}</strong>
                <span className="hint">tokens without cache reads, {ax.calls.toLocaleString(UI_LOCALE)} model calls</span>
              </div>
            </div>
            <div className="compare-split" role="img" aria-label={`${compact(ax.tokens)} tokens: ${Math.round(share * 100)}% cache reads`}>
              <span className="compare-split-new" style={{ flexGrow: Math.max(ax.tokensWithoutCacheRead, 1) }} />
              <span className="compare-split-cache" style={{ flexGrow: Math.max(ax.cacheRead, 0) }} />
            </div>
            <p className="hint compare-legend">
              <span><span className="usage-swatch compare-swatch-new" /> new input, output and cache writes {compact(ax.tokensWithoutCacheRead)}</span>
              <span><span className="usage-swatch compare-swatch-cache" /> cache reads {compact(ax.cacheRead)} ({Math.round(share * 100)}%)</span>
            </p>
            <details className="usage-how compare-why">
              <summary>Why Claude and ax differ</summary>
              <ul className="compare-why-list">
                <li><strong>A share, not tokens.</strong> Claude reports how much of the plan's limit is used. The limit is not a published token count, so a percentage cannot be turned into tokens.</li>
                <li><strong>Cache reads.</strong> They count toward ax's total but weigh far less against a limit than new input.</li>
                <li><strong>Sessions without a transcript on this machine.</strong> Cloud and remote sessions, and other computers, use the same limit but leave no transcript here.
                  {compare.statuslineSessions > 0 && <> Of the {compare.statuslineSessions.toLocaleString(UI_LOCALE)} sessions that reported to the status line this week, {compare.sessionsWithoutTranscript.toLocaleString(UI_LOCALE)} have no transcript ax read.</>}
                </li>
              </ul>
            </details>
          </>
        )}
      </div>
    </PageCard>
  );
}

/** ax's sessions by token share, like Claude's own thread view. */
export function TopThreadsCard({ threads, compare, loading, className, onOpen }: { threads: Threads | null; compare: Compare | null; loading: boolean; className: string; onOpen?: (sessionId: string) => void }) {
  const rows = threads?.top ?? [];
  return (
    <PageCard
      title="Top threads"
      description={threads ? `Claude Code sessions by share of ${compact(threads.total)} tokens in the same week; subagents count toward their session.` : 'Claude Code sessions by token share.'}
      className={className}
    >
      <div className="card-body usage-scroll">
        {loading ? <Skeleton lines={5} /> : !threads || rows.length === 0 ? <PageEmpty title="No Claude Code sessions in this window" /> : (
          <>
            <VirtualItems items={rows} what="threads">{(shown) => (
              <ol className="thread-list" aria-label="Top threads">
                {shown.map((t) => (
                  <li key={t.sessionId} className="thread-row">
                    <span className="thread-name" title={`${threadTitle(t)}\nSession ${t.sessionId}${t.project ? `\n${t.project}` : ''}`}>
                      {onOpen
                        ? <button type="button" className="thread-title link-button" title={`Open session ${t.sessionId}`} onClick={() => onOpen(t.sessionId)}>{threadTitle(t)}</button>
                        : <span className="thread-title">{threadTitle(t)}</span>}
                      <span className="thread-id mono">{t.project ? t.project.split('/').filter(Boolean).pop() : t.sessionId.slice(0, 8)}</span>
                    </span>
                    <span className="thread-bar" aria-hidden="true"><span style={{ width: `${Math.round((t.tokens / Math.max(1, rows[0]?.tokens ?? 1)) * 100)}%` }} /></span>
                    <span className="thread-tokens num">{compact(t.tokens)}</span>
                    <span className="thread-share num">{t.share > 0 && t.share < 0.01 ? '<1%' : `${Math.round(t.share * 100)}%`}</span>
                  </li>
                ))}
              </ol>
            )}</VirtualItems>
            {threads.otherThreads > 0 && <p className="hint">{threads.otherThreads.toLocaleString(UI_LOCALE)} more {threads.otherThreads === 1 ? 'session' : 'sessions'}: {compact(threads.otherTokens)} tokens.</p>}
            <p className="hint thread-unseen">
              <Icon name="eye-closed" /> Usage ax cannot see: not computable, because Claude reports a share of the limit and no token total.
              {compare && compare.sessionsWithoutTranscript > 0 && <> {compare.sessionsWithoutTranscript.toLocaleString(UI_LOCALE)} {compare.sessionsWithoutTranscript === 1 ? 'session' : 'sessions'} reported to the status line without a transcript here.</>}
            </p>
          </>
        )}
      </div>
    </PageCard>
  );
}
