import { compact } from '../logModel';
import { UI_LOCALE } from '../locale.ts';
import {
  LIMIT_RANGES, cacheReadShare, limitRangeLabel, limitRangeWords, limitTone, pctLabel, sparkline, threadTitle,
  type Compare, type LimitRange, type LimitWindow, type PlanLimits, type Threads,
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
export function PlanLimitsCard({ limits, loading, unsupported, range, onRange, className }: {
  limits: PlanLimits | null; loading: boolean; unsupported: boolean; range: LimitRange; onRange: (r: LimitRange) => void; className: string;
}) {
  return (
    <PageCard
      title="Plan limits (according to Claude)"
      description="Share of each limit used, as Claude Code reports it to ax statusline."
      className={className}
      actions={<Segmented label="Limits history" value={range} options={LIMIT_RANGES} render={limitRangeLabel} onChange={onRange} />}
    >
      <div className="card-body usage-scroll">
        {loading ? <Skeleton lines={3} /> : unsupported ? (
          <PageEmpty title="This ax records no plan limits"><span className="hint">Update ax to see Claude's limits here.</span></PageEmpty>
        ) : !limits || limits.windows.length === 0 ? (
          <PageEmpty title="No readings from Claude yet"><StatuslineHint limits={limits} /></PageEmpty>
        ) : (
          <>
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
                    <span className="limit-when hint">read {ago(w.capturedAt)}{w.model ? ` · ${w.model}` : ''}</span>
                  </li>
                );
              })}
            </ul>
            <p className="hint">
              {limits.snapshots.toLocaleString(UI_LOCALE)} {limits.snapshots === 1 ? 'reading' : 'readings'} in {limitRangeWords(range)}. Dashed lines are resets. Claude Code only sends the windows your plan has
              {limits.windows.some((w) => w.window === 'five_hour') ? '' : '; it sent no 5-hour window'}.
            </p>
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
            <div className="compare-cols">
              <section aria-label="According to Claude">
                <h4>According to Claude</h4>
                {compare.claude ? (
                  <dl className="usage-facts">
                    <div><dt>Week used</dt><dd className="num"><strong>{pctLabel(compare.claude.usedPercentage)}</strong> of the limit</dd></div>
                    {compare.claude.resetsAt !== null && <div><dt>Resets</dt><dd>{resetLabel(compare.claude.resetsAt)}</dd></div>}
                    <div><dt>Tokens</dt><dd className="hint">not reported: Claude Code sends a share of the limit</dd></div>
                  </dl>
                ) : <p className="hint">No reading yet.</p>}
              </section>
              <section aria-label="According to ax">
                <h4>According to ax</h4>
                <dl className="usage-facts">
                  <div><dt>Tokens</dt><dd className="num"><strong>{compact(ax.tokens)}</strong> with cache reads</dd></div>
                  <div><dt>Without cache reads</dt><dd className="num"><strong>{compact(ax.tokensWithoutCacheRead)}</strong></dd></div>
                  <div><dt>Cache reads</dt><dd className="num">{compact(ax.cacheRead)} ({Math.round(share * 100)}%)</dd></div>
                  <div><dt>Model calls</dt><dd className="num">{ax.calls.toLocaleString(UI_LOCALE)}</dd></div>
                </dl>
              </section>
            </div>
            <h4 className="compare-why">Why the figures differ</h4>
            <ul className="compare-why-list">
              <li><strong>A share, not tokens.</strong> Claude reports how much of the plan's limit is used. The limit is not a published token count, so a percentage cannot be turned into tokens.</li>
              <li><strong>Cache reads.</strong> {compact(ax.cacheRead)} of ax's {compact(ax.tokens)} tokens are cache reads ({Math.round(share * 100)}%). They count toward ax's total but weigh far less against a limit than new input.</li>
              <li><strong>Sessions without a transcript on this machine.</strong> Cloud and remote sessions, and other computers, use the same limit but leave no transcript here.
                {compare.statuslineSessions > 0 && <> Of the {compare.statuslineSessions.toLocaleString(UI_LOCALE)} sessions that reported to the status line this week, {compare.sessionsWithoutTranscript.toLocaleString(UI_LOCALE)} have no transcript ax read.</>}
              </li>
              <li><strong>API list prices.</strong> The cost on this page is what the calls would cost through the API. A subscription is a fixed price; the limit, not the list price, is what runs out.</li>
            </ul>
          </>
        )}
      </div>
    </PageCard>
  );
}

/** ax's sessions by token share, like Claude's own thread view. */
export function TopThreadsCard({ threads, compare, loading, className }: { threads: Threads | null; compare: Compare | null; loading: boolean; className: string }) {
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
              <ul className="thread-list" aria-label="Top threads">
                {shown.map((t) => (
                  <li key={t.sessionId} className="thread-row">
                    <span className="thread-name" title={`${threadTitle(t)}\nSession ${t.sessionId}${t.project ? `\n${t.project}` : ''}`}>
                      <span className="thread-title">{threadTitle(t)}</span>
                      <span className="thread-id mono">{t.sessionId.slice(0, 8)}</span>
                    </span>
                    <span className="thread-bar" aria-hidden="true"><span style={{ width: `${Math.round(t.share * 100)}%` }} /></span>
                    <span className="thread-tokens num">{compact(t.tokens)}</span>
                    <span className="thread-share num">{t.share > 0 && t.share < 0.01 ? '<1%' : `${Math.round(t.share * 100)}%`}</span>
                  </li>
                ))}
              </ul>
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
