import { useEffect, useMemo, useRef, useState, type CSSProperties, type FormEvent, type RefObject } from 'react';
import type { Tool } from '../api';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import {
  SAVINGS_PERIODS, MORE_SAVINGS_PERIODS, ALL_SAVINGS_PERIODS, latestCount, axisTicks, compact, cumulativeSaved, periodLabel,
  type SavingsPeriod,
} from '../logModel';
import { ClaudeVsAxCard, PlanLimitsCard, TopThreadsCard } from '../components/planLimits';
import { LIMIT_RANGES, clientsInUse, limitTone, limitsArgs, pctLabel, planLimitsFrom, type LimitRange, type PlanLimits } from '../planLimitsModel';
import { AdviceItem, BudgetReset, ImportNow, MonthSavingsFacts, MonthUsageBlock, NoSavingsNote, TranscriptSources } from '../components/usageCards';
import {
  adviceFrom, apiValueMultiple, budgetDraftFrom, budgetDraftProblem, budgetFrom, budgetMoney, budgetSetArgs, callSummaryFrom, economicsFrom, hasMonthUsage, hasSessionUse, importFrom,
  meterReading, money, monthSavingsFrom, monthUsageFrom, overBudgetUsd, percentOf, summaryArgs,
  BREAKDOWNS, CHART_SPLITS, OTHER_SERIES, breakdownLabel, chartSeries, inputUsdPerToken, seriesOfRow, seriesValues, type ChartSeries, type ChartSplit, type SummaryBucket, savingShares, toolGroups, type BudgetSettings, type Breakdown, type CallSummary, type SavingGroup,
  type Billing, type Budget, type BudgetCurrency, type BudgetDraft, type Economics, type SubscriptionPlan,
} from '../usageModel';
import { useModeAllows, useNavigation, usePersistentState, useQuery, useStore, useToast } from '../store/hooks';
import { Segmented, Switch } from '../ui/Controls';
import { FormField, FormFooter, FormGrid, FormGroup, OptionRows, ToggleRow, UnitInput } from '../ui/Form';
import Dialog from '../ui/Dialog';
import Icon from '../ui/Icon';
import { PageCard, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';
import '../styles/pages/environment.css';
import { VirtualItems } from '../ui/VirtualList';
import { UI_LOCALE } from '../locale.ts';

// The cost card answers at once; an import still running refreshes it through the live feed.
const COST_ARGS = { wait: false };
const NO_ARGS = {};
const CURRENCIES: readonly BudgetCurrency[] = ['USD', 'EUR'];
const BILLINGS: readonly Billing[] = ['subscription', 'api'];

/**
 * How each figure on the page is calculated, shown under "How these figures
 * are calculated". Every figure comes from ax's own data: the call log
 * (mcp_call_log), the imported agent transcripts (agent_usage_event) and the
 * synced price catalog (model_price_daily).
 */
export const HOW_CALCULATED: readonly (readonly [figure: string, formula: string])[] = [
  ['Calls in the period', 'Every call in the call log of this project in the period, totalled by ax over the whole period. Calls an ax part made itself (internal) are left out of every figure.'],
  ['Tokens saved', 'Per graph answer (explore, node, search, callers, callees and the like): the tokens of the files the answer points to, read whole, minus the tokens the answer sent; never below 0. Summed over the period.'],
  ['Without ax', 'The tokens of those files read whole, summed. Share saved = tokens saved / without ax.'],
  ['Actually sent', 'The tokens the counting graph answers sent (answer characters / 4).'],
  ['Saved per call', 'Tokens saved / calls that count. The median is over the calls that saved more than 0.'],
  ['File reads avoided', 'The files the counting answers pointed to, summed.'],
  ['Calls that save', 'Calls that saved more than 0 tokens, of all calls in the period.'],
  ['Model calls and tokens', 'One model call is one API response in a Claude Code (chat and subagent), Cursor or Copilot transcript on this machine, counted once by its message id. Tokens are what the response reported: input, output, cache read and cache write.'],
  ['Cost at API list prices', 'Per call: input × input price + output × output price + cache read × cache-read price + cache write × cache-write price, with the model\'s price from the synced catalog (USD per million tokens). On a subscription this is what the calls would cost through the API, not what you pay.'],
  ['Currency', 'Prices are in USD. A euro budget converts every amount with its own rate: euros = dollars / USD per EUR. Without a rate, amounts stay in USD.'],
  ['Budget', 'Month-to-date cost at list prices against the monthly budget; projected = spend so far / working days passed × working days in the month. On a subscription the plan\'s share comes from Claude; the list-price value is still shown against the budget, as a comparison.'],
  ['Savings worth', 'Tokens saved this month × the input price of the reference model.'],
];

/** The budget ring: it fills up to the budget, and far above it shows the multiple. */
function Meter({ percent }: { percent: number }) {
  const reading = meterReading(percent);
  const r = 52;
  const c = 2 * Math.PI * r;
  return (
    <svg className={`meter meter--${reading.tone}`} viewBox="0 0 120 120" role="img" aria-label={reading.spoken}>
      <circle className="meter-track" cx="60" cy="60" r={r} />
      <circle className="meter-value" cx="60" cy="60" r={r} strokeDasharray={`${(reading.ring / 100) * c} ${c}`} transform="rotate(-90 60 60)" />
      <text x="60" y="58" textAnchor="middle" className="meter-number">{reading.value}</text>
      <text x="60" y="76" textAnchor="middle" className="meter-label">{reading.label}</text>
    </svg>
  );
}

function Bars({ rows, unit, open }: { rows: { label: string; value: number; hint?: string }[]; unit: string; open?: (label: string) => void }) {
  const max = Math.max(1, ...rows.map((r) => r.value));
  return (
    <VirtualItems items={rows} what="rows">{(shown) => (<ul className="tool-bars usage-bars">
      {shown.map((row, index) => (
        <li key={row.label} style={{ animationDelay: `${index * 30}ms` }}>
          <span className="tool-bar">
            {open
              ? <button type="button" className="tool-bar-name mono link-button" title={`Open the calls of ${row.label} in the call log`} onClick={() => open(row.label)}>{row.label}</button>
              : <span className="tool-bar-name mono">{row.label}</span>}
            <span className="tool-bar-track"><span style={{ width: `${Math.round((row.value / max) * 100)}%` }} /></span>
            <span className="tool-bar-num num">{compact(row.value)}</span>
            <span className="tool-bar-meta">{row.hint ?? unit}</span>
          </span>
        </li>
      ))}
    </ul>)}</VirtualItems>
  );
}

function Tile({ icon, value, label, hint, tone, index }: { icon: string; value: string; label: string; hint?: string | undefined; tone?: 'ok' | 'warn' | 'danger' | undefined; index: number }) {
  return (
    <div className={`env-tile${tone ? ` env-tile--${tone}` : ''}`} style={{ animationDelay: `${index * 60}ms` }}>
      <span className="env-tile-icon" aria-hidden="true"><Icon name={icon} /></span>
      <span className="env-tile-value num">{value}</span>
      <span className="env-tile-label">{label}</span>
      {hint && <span className="env-tile-hint" title={hint}>{hint}</span>}
    </div>
  );
}

/**
 * The first tile: what was saved, what was used, what it would have been
 * without ax (tokens, and money at the reference input price), and the saving
 * split by kind. Clicking the bar opens the full split below.
 */
function SavingsTile({ summary, rate, model, settings, onSplit }: { summary: CallSummary | null; rate: number | null; model: string; settings: BudgetSettings | null; onSplit: () => void }) {
  const saved = summary?.saved ?? 0;
  const without = summary?.withoutAx ?? 0;
  const used = summary?.sent ?? 0;
  const shares = savingShares(summary?.byKind ?? [], saved);
  return (
    <div className="env-tile env-tile--ok usage-savings-tile">
      <span className="env-tile-icon" aria-hidden="true"><Icon name="pass" /></span>
      <span className="env-tile-value num">{compact(saved)}</span>
      <span className="env-tile-label">tokens saved ({pct(saved, without)}%)</span>
      <dl className="usage-savings-facts">
        <div><dt>Used</dt><dd className="num">{compact(used)}{rate !== null && <span className="hint"> · {budgetMoney(used * rate, settings)}</span>}</dd></div>
        <div><dt>Without ax</dt><dd className="num">{compact(without)}{rate !== null && <span className="hint"> · {budgetMoney(without * rate, settings)}</span>}</dd></div>
        <div><dt>Saved</dt><dd className="num ok-text">{compact(saved)}{rate !== null && <span className="hint"> · {budgetMoney(saved * rate, settings)}</span>}</dd></div>
      </dl>
      {shares.length > 0 && (
        <button type="button" className="usage-split-bar" onClick={onSplit} title="Open the full split">
          <span className="usage-split-track" aria-hidden="true">
            {shares.map((x) => <span key={x.key} className={`usage-split-seg usage-split-seg--${x.key}`} style={{ width: `${x.percent}%` }} />)}
          </span>
          <span className="usage-split-legend">
            {shares.map((x) => <span key={x.key}><i className={`usage-split-dot usage-split-seg--${x.key}`} />{x.label} {Math.round(x.percent)}%</span>)}
          </span>
        </button>
      )}
      {rate !== null && model && <span className="env-tile-hint">Money at the input price of {model}.</span>}
    </div>
  );
}

/** "27 Nov, 14:05" or "14:05" when the day is today. */
function when(ms: number): string {
  const d = new Date(ms);
  const sameDay = d.toDateString() === new Date().toDateString();
  return sameDay
    ? d.toLocaleTimeString(UI_LOCALE, { hour: '2-digit', minute: '2-digit' })
    : d.toLocaleString(UI_LOCALE, { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
}

const pct = percentOf;
/** A share as a whole percentage, "<1%" for a share above 0 that rounds to 0. */
const shareLabel = (part: number, whole: number) => (part > 0 && percentOf(part, whole) === 0 ? '<1%' : `${percentOf(part, whole)}%`);

/**
 * Budget, token savings, token use, the busiest tools and savings advice, as
 * one dashboard that fits the screen; each card scrolls on its own.
 */
export function UsagePage({ tools }: { tools: readonly Tool[] }) {
  const nav = useNavigation();
  const has = (name: string) => tools.some((t) => t.name === name);
  const proMode = useModeAllows('pro');
  const budgetQ = useQuery('ax_budget', has('ax_budget') ? NO_ARGS : null, { refreshMs: 60_000 });
  const costQ = useQuery(has('ax_cost') ? 'ax_cost' : 'ax_tool_economics', has('ax_cost') || has('ax_tool_economics') ? COST_ARGS : null, { refreshMs: 60_000 });
  const adviceQ = useQuery('ax_optimization_advice', has('ax_optimization_advice') ? NO_ARGS : null, { refreshMs: 120_000 });
  const [storedPeriod, setPeriod] = usePersistentState<SavingsPeriod>('usage:savings-period', 'latest-500');
  const period: SavingsPeriod = ALL_SAVINGS_PERIODS.includes(storedPeriod) ? storedPeriod : 'latest-500';
  const [range, setRange] = usePersistentState<{ from: string; to: string }>('usage:savings-range', { from: isoDay(Date.now() - 30 * 86_400_000), to: isoDay(Date.now()) });
  // ax totals the period over every call; the page no longer adds up one page of the log.
  const logArgs = useMemo(() => summaryArgs(period, Date.now(), range), [period, range]);
  const logsQ = useQuery('ax_logs', has('ax_logs') ? logArgs : null, { refreshMs: 30_000 });
  const [storedRange, setLimitRange] = usePersistentState<LimitRange>('usage:limits-range', '30d');
  const limitRange: LimitRange = LIMIT_RANGES.includes(storedRange) ? storedRange : '30d';
  const limitArgs = useMemo(() => limitsArgs(limitRange), [limitRange]);
  const limitsQ = useQuery('ax_cost', has('ax_cost') ? limitArgs : null, { refreshMs: 60_000 });
  const limits = limitsQ.result && !limitsQ.result.isError ? planLimitsFrom(limitsQ.result.structuredContent) : null;
  // An ax without the action answers an error or the month's usage.
  const limitsUnsupported = !!limitsQ.result && limits === null;
  const [editing, setEditing] = useState(false);
  const [resetting, setResetting] = useState<'reset' | 'undo' | null>(null);

  const budget = budgetQ.result ? budgetFrom(budgetQ.result.structuredContent, budgetQ.result.text) : null;
  const economics = costQ.result ? economicsFrom(costQ.result.structuredContent) : null;
  const monthUsage = costQ.result ? monthUsageFrom(costQ.result.structuredContent) : null;
  const transcripts = costQ.result ? importFrom(costQ.result.structuredContent) : null;
  const monthSavings = costQ.result ? monthSavingsFrom(costQ.result.structuredContent) : null;
  // A long import answers "running": look again until it is done.
  const importRunning = transcripts?.state === 'running';
  const refetchCost = costQ.refetch;
  useEffect(() => {
    if (!importRunning) return undefined;
    const timer = window.setTimeout(() => void refetchCost(), 3000);
    return () => window.clearTimeout(timer);
  }, [importRunning, refetchCost, costQ.result]);
  const budgetReading = budget?.percentUsed != null ? meterReading(budget.percentUsed) : null;
  const advice = adviceQ.result ? adviceFrom(adviceQ.result.structuredContent) : null;
  const summary = useMemo(() => callSummaryFrom(logsQ.result?.structuredContent), [logsQ.result]);
  const clients = useMemo(() => clientsInUse(limits, summary?.byAgent ?? []), [limits, summary]);
  // ax_budget is offered to admin keys only; an older server cannot store a budget.
  const canEditBudget = proMode && has('ax_budget') && budget?.settings != null;
  const logs = has('ax_logs');
  const subscription = budget?.settings?.billing === 'subscription';
  const [storedBreakdown, setBreakdown] = usePersistentState<Breakdown>('usage:breakdown-v2', 'area');
  const breakdown: Breakdown = BREAKDOWNS.includes(storedBreakdown) ? storedBreakdown : 'area';
  const [storedSplit, setChartSplit] = usePersistentState<ChartSplit>('usage:chart-split-v2', 'area');
  const chartSplit: ChartSplit = CHART_SPLITS.includes(storedSplit) ? storedSplit : 'area';
  // The series pointed at in the chart or the breakdown: the other one lights it up too.
  const [linked, setLinked] = useState<string | null>(null);
  /** Drill-downs: a tool opens the call log on that tool, a session the Sessions page on it. */
  const openTool = (tool: string) => nav.go('activity-logs', `tool:${tool}`);
  const openSession = (id: string) => nav.go('memory-sessions', id);
  const latest = latestCount(period) !== null;

  const span = summary && summary.from !== null && summary.to !== null
    ? `${latest ? `Latest ${summary.calls.toLocaleString(UI_LOCALE)} calls` : `${period === 'custom' ? `${range.from} to ${range.to}` : periodLabel(period)}: all ${summary.calls.toLocaleString(UI_LOCALE)} calls`}, from ${when(summary.from)} to ${when(summary.to)}`
    : logsQ.loading ? 'Totalling every call of this period…' : logsQ.result && !summary ? 'This ax answers no period totals; update ax to see them' : 'No calls in this period';
  const s = summary;
  const plan = budget?.settings?.plan ?? null;
  const week = planUse(limits, plan);
  const apiMultiple = budget?.month ? apiValueMultiple(budget.month.spentUsd, plan) : null;
  const budgetTile = subscription && week
    ? { value: `${Math.round(week.usedPercentage)}%`, label: week.vendor === 'Claude' ? 'of the plan week' : `${week.label.toLowerCase()} used`, hint: `${plan ? plan.name : 'your plan'}, according to ${week.vendor}${budget?.month ? `; worth ${budgetMoney(budget.month.spentUsd, budget.settings)} at API prices` : ''}` }
    : subscription && budget?.month
    ? { value: budgetMoney(budget.month.spentUsd, budget.settings), label: 'worth at API prices', hint: `this month${apiMultiple !== null ? `, ${apiMultiple.toLocaleString(UI_LOCALE, { maximumFractionDigits: 1 })}× ${plan ? plan.name : 'the plan'}` : ''}; you pay the plan price` }
    : { value: budgetReading ? budgetReading.value : '–', label: budgetReading && budgetReading.label !== 'used' ? budgetReading.label : 'budget used', hint: budget?.amount ? `${budget.percentUsed != null ? `${Math.round(budget.percentUsed)}% ` : ''}of ${budget.amount} this month at list prices` : 'no monthly budget set' };

  return (
    <PageShell className="page--wide usage-dash">
      <PageHero
        eyebrow="Activity"
        title="Usage"
        subtitle="Budget, tokens and what the graph saved agents from reading. Every card scrolls on its own."
        actions={logs ? (
          <>
            <PeriodPicker period={period} onPeriod={setPeriod} range={range} onRange={setRange} />
            <button type="button" className="btn btn-subtle btn-sm" onClick={() => nav.go('activity-logs')}>Call log <Icon name="arrow-right" /></button>
          </>
        ) : undefined}
      />

      {logs && (
        <>
          <div className="env-hero usage-hero" role="group" aria-label="Savings in numbers">
            <SavingsTile summary={s} rate={inputUsdPerToken(monthSavings)} model={monthSavings?.referenceModel ?? ''} settings={budget?.settings ?? null} onSplit={() => document.querySelector('.usage-a-tools')?.scrollIntoView({ behavior: 'smooth', block: 'center' })} />
            <Tile index={2} icon="graph" value={compact(s?.savedPerCall ?? 0)} label="saved per call" hint={`median ${compact(s?.medianSaved ?? 0)} of the calls that saved`} />
            <Tile index={3} icon="files" value={compact(s?.filesAvoided ?? 0)} label="file reads avoided" hint="files the graph answers pointed to" />
            <Tile index={4} icon="pie-chart" value={shareLabel(s?.savingCalls ?? 0, s?.calls ?? 0)} label="calls that save" hint={`${(s?.savingCalls ?? 0).toLocaleString(UI_LOCALE)} of ${(s?.calls ?? 0).toLocaleString(UI_LOCALE)} calls`} />
            <Tile
              index={5}
              icon="credit-card"
              tone={subscription ? (week ? meterReading(week.usedPercentage).tone : undefined) : budgetReading && budgetReading.tone !== 'ok' ? budgetReading.tone : undefined}
              value={budgetTile.value}
              label={budgetTile.label}
              hint={budgetTile.hint}
            />
          </div>
          <p className="usage-span">
            <Icon name="clock" /> {span}.
            {s && s.internalCalls > 0 && <span className="hint"> {s.internalCalls.toLocaleString(UI_LOCALE)} internal {s.internalCalls === 1 ? 'call' : 'calls'} of ax itself left out.</span>}
            <span className="hint"> A saving is what reading the files would have cost minus what the graph answer sent. Only graph answers (explore, node, search and the like) can save; other calls count as calls.</span>
          </p>
          <HowCalculated />
          {monthSavings && <NoSavingsNote savings={monthSavings} />}
        </>
      )}

      <div className="usage-board">
        {has('ax_cost') && (
          <>
            <PlanLimitsCard limits={limits} loading={limitsQ.loading && !limitsQ.result} unsupported={limitsUnsupported} range={limitRange} onRange={setLimitRange} className="usage-a-limits" clients={clients} />
            {/* Claude's own cards only where Claude runs: a Copilot machine gets none. */}
            {clients.has('claude') && <ClaudeVsAxCard compare={limits?.compare ?? null} loading={limitsQ.loading && !limitsQ.result} className="usage-a-compare" />}
            {clients.has('claude') && <TopThreadsCard threads={limits?.threads ?? null} compare={limits?.compare ?? null} loading={limitsQ.loading && !limitsQ.result} className="usage-a-threads" onOpen={openSession} />}
          </>
        )}
        {logs && (
          <PageCard
            title="Tokens over time"
            description={`Sent and saved per time slice; saved split by ${breakdownLabel(chartSplit).toLowerCase()}. The line is the running total saved.`}
            className="usage-a-chart"
            actions={<Segmented label="Split saved tokens by" value={chartSplit} options={CHART_SPLITS} render={breakdownLabel} onChange={setChartSplit} />}
          >
            <div className="card-body usage-chart-body">
              {logsQ.loading ? <Skeleton lines={5} /> : !s || s.calls === 0 ? <PageEmpty title="No calls in this period" /> : <SavingsChart buckets={s.timeline} split={chartSplit} linked={linked} onLink={setLinked} play={`${period}|${chartSplit}|${period === 'custom' ? `${range.from}|${range.to}` : ''}`} />}
            </div>
          </PageCard>
        )}

        {logs && (
          <PageCard
            title="Where the savings come from"
            description={breakdownHint(breakdown)}
            className="usage-a-tools"
            actions={<Segmented label="Split savings by" value={breakdown} options={BREAKDOWNS} render={breakdownLabel} onChange={setBreakdown} />}
          >
            <div className="card-body usage-scroll">
              {logsQ.loading ? <Skeleton lines={5} /> : !s || s.countingCalls === 0 ? (
                <PageEmpty title="No savings measured in this period"><span className="hint">Savings are counted for graph answers that replace reading files, such as explore, node and search.</span></PageEmpty>
              ) : breakdown === 'flow' ? (
                <FlowFacts summary={s} />
              ) : (
                <SavingsTable
                  groups={groupsFor(s, breakdown)}
                  summary={s}
                  what={breakdownLabel(breakdown).toLowerCase()}
                  mono={breakdown === 'tool' || breakdown === 'session' || breakdown === 'area'}
                  open={breakdown === 'tool' ? openTool : breakdown === 'session' ? openSession : undefined}
                  link={(key) => seriesOfRow(key, chartSeries(s.timeline, chartSplit), breakdown === chartSplit)}
                  linked={linked}
                  onLink={setLinked}
                />
              )}
            </div>
          </PageCard>
        )}

        {logs && (
          <PageCard title="Savings detail" description="The calls behind the figures." className="usage-a-detail">
            <div className="card-body usage-scroll">
              {monthSavings && <MonthSavingsFacts savings={monthSavings} settings={budget?.settings ?? null} />}
              {logsQ.loading ? <Skeleton lines={4} /> : !s?.best ? (monthSavings ? null : <PageEmpty title="Nothing saved in this period" />) : (
                <dl className="usage-facts">
                  <div><dt>Best single call</dt><dd><span className="mono">{s.best.tool}</span> saved <strong className="num">{s.best.saved.toLocaleString(UI_LOCALE)}</strong> tokens at {when(s.best.at)}{s.best.files ? `, ${s.best.files.toLocaleString(UI_LOCALE)} files not read` : ''}</dd></div>
                  <div><dt>Saved per call</dt><dd><strong className="num">{s.savedPerCall.toLocaleString(UI_LOCALE)}</strong> on average, <strong className="num">{s.medianSaved.toLocaleString(UI_LOCALE)}</strong> median</dd></div>
                  <div><dt>Most saved by</dt><dd><span className="mono">{s.perTool[0]?.tool ?? '–'}</span>, {pct(s.perTool[0]?.saved ?? 0, s.saved)}% of all savings</dd></div>
                  <div><dt>Share saved</dt><dd><strong className="num">{pct(s.saved, s.withoutAx)}%</strong> of {compact(s.withoutAx)} tokens an agent would have read</dd></div>
                  <div><dt>Errors</dt><dd>{s.errors.toLocaleString(UI_LOCALE)} of {s.calls.toLocaleString(UI_LOCALE)} calls failed</dd></div>
                </dl>
              )}
            </div>
          </PageCard>
        )}

        {has('ax_budget') && (
          <PageCard
            title="Budget"
            description={subscription
              ? 'What you pay, and what the same calls are worth at API prices.'
              : 'This month\'s model calls at API list prices, against this project\'s budget.'}
            className="usage-a-budget"
            actions={canEditBudget ? (
              <>
                {budget?.settings?.enabled && budget.month && budget.month.resetAt === null && (
                  <button type="button" className="btn btn-subtle btn-sm" onClick={() => setResetting('reset')}><Icon name="refresh" /> Reset</button>
                )}
                <button type="button" className="btn btn-subtle btn-sm" onClick={() => setEditing(true)}><Icon name="edit" /> Edit budget</button>
              </>
            ) : undefined}
          >
            <div className="card-body usage-scroll">
              {budgetQ.loading ? <Skeleton lines={4} /> : !budget ? <PageEmpty title="No budget information" /> : (
                subscription ? (
                  <SubscriptionBudget budget={budget} plan={plan} week={week} canEdit={canEditBudget} onUndo={() => setResetting('undo')} />
                ) : (
                  <>
                  <section className="usage-budget-body" aria-label="API budget">
                    {budget.percentUsed !== null ? <Meter percent={budget.percentUsed} /> : <Icon name="credit-card" className="budget-icon" />}
                    <div className="budget-text">
                      <div className="detail-badges">
                        <Badge icon={budget.decision === 'allow' ? 'pass' : budget.decision === 'deny' ? 'error' : 'warning'} label={budget.decision} tone={budget.decision === 'allow' ? 'ok' : budget.decision === 'deny' ? 'danger' : 'warn'} />
                        <Badge icon={budget.enforced ? 'lock' : 'unlock'} label={budget.enforced ? 'enforced' : 'advice only'} />
                        {budget.settings && !budget.settings.enabled && <Badge icon="info" label="no budget set" />}
                        {budget.settings && <Badge icon="info" label="API billing" />}
                      </div>
                      {budget.amount && <p className="budget-amount">Budget <strong>{budget.amount}</strong> per month</p>}
                      <BudgetMonthFigures budget={budget} />
                      {budget.month && budget.month.resetAt !== null && (
                        <p className="hint usage-reset">
                          <Icon name="history" /> Counting since {when(budget.month.resetAt)}. {budgetMoney(budget.month.spentBeforeResetUsd, budget.settings)} before that this month is not counted.
                          {canEditBudget && <button type="button" className="btn btn-subtle btn-sm" onClick={() => setResetting('undo')}>Undo reset</button>}
                        </p>
                      )}
                    </div>
                  </section>
                  </>
                )
              )}
              {budget?.note && !subscription && <p className="hint usage-note">{budget.note}</p>}
            </div>
          </PageCard>
        )}

        {(has('ax_cost') || has('ax_tool_economics')) && (
          <PageCard
            title="Tokens and cost"
            description={subscription
              ? 'Model calls this month on this machine, at API list prices. You pay a subscription, so this is what they would cost through the API.'
              : 'Model calls this month on this machine, at API list prices.'}
            className="usage-a-cost"
            actions={transcripts ? <ImportNow tool={has('ax_cost') ? 'ax_cost' : 'ax_tool_economics'} running={importRunning} /> : undefined}
          >
            <div className="card-body usage-scroll">
              {costQ.loading ? <Skeleton lines={5} /> : !hasMonthUsage(monthUsage) && !hasSessionUse(economics) ? (
                <PageEmpty title="No model use recorded this month">
                  <span className="hint">Tokens and cost come from the transcripts of the coding agents (Claude Code, Cursor, Copilot) on the machine Ax runs on. Calls to Ax itself are in the call log.</span>
                </PageEmpty>
              ) : (
                <>
                  {monthUsage && hasMonthUsage(monthUsage) && <MonthUsageBlock usage={monthUsage} />}
                  {economics && hasSessionUse(economics) && <SessionBlock economics={economics} />}
                </>
              )}
              {!costQ.loading && transcripts && <TranscriptSources status={transcripts} when={when} />}
            </div>
          </PageCard>
        )}

        {logs && (
          <PageCard title="Busiest tools" description={`All ${(s?.calls ?? 0).toLocaleString(UI_LOCALE)} calls in this period, by tool, with the tokens their answers sent.`} className="usage-a-busy">
            <div className="card-body usage-scroll">
              {logsQ.loading ? <Skeleton lines={5} /> : !s || s.busiest.length === 0 ? <PageEmpty title="No calls yet" /> : (
                <Bars rows={s.busiest.map((t) => ({ label: t.tool, value: t.calls, hint: `${compact(t.tokens)} tok` }))} unit="calls" open={openTool} />
              )}
            </div>
          </PageCard>
        )}

        {has('ax_optimization_advice') && (
          <PageCard title="Savings advice" description={advice && advice.avoidableTokens > 0 ? `${compact(advice.avoidableTokens)} tokens could be avoided.` : 'Where a cheaper call would do.'} className="usage-a-advice">
            <div className="card-body usage-scroll">
              {adviceQ.loading ? <Skeleton lines={5} /> : !advice || advice.items.length === 0 ? <PageEmpty title="No advice: nothing to save right now." /> : (
                <ul className="advice-list">
                  {advice.items.map((item, index) => <AdviceItem key={`${item.rule}:${item.label}:${item.alternative}`} item={item} index={index} />)}
                </ul>
              )}
            </div>
          </PageCard>
        )}
      </div>
      {editing && budget?.settings && <BudgetEditor budget={budget} onClose={() => setEditing(false)} />}
      {resetting && budget?.month && <BudgetReset budget={budget} undo={resetting === 'undo'} onClose={() => setResetting(null)} />}
    </PageShell>
  );
}

/** Month-to-date list-price cost next to the budget, in the budget's currency. */
const BREAKDOWN_HINTS: Record<Breakdown, string> = {
  area: 'Where in the repo the files are that ax answered from instead: the folder most of an answer\'s files sit in.',
  language: 'The language of the files ax answered from, by the most common one in each answer.',
  kind: 'How each counting call saved: files it did not read or a repeated call from the chat cache. A lookup that found nothing, or an answer that named no files, saves nothing: its tokens are plain use.',
  flow: 'Inbound is what ax put into the agent\'s context; outbound is what the agent wrote to ask.',
  tool: 'Only calls that count toward savings, per tool.',
  agent: 'Per agent, from the session the call joined.',
  session: 'The sessions that saved most in this period.',
  transport: 'Calls through the MCP server against calls from the ax command line.',
};
const breakdownHint = (b: Breakdown): string => BREAKDOWN_HINTS[b];

function groupsFor(s: CallSummary, b: Breakdown): SavingGroup[] {
  switch (b) {
    case 'kind': return s.byKind;
    case 'area': return s.byArea;
    case 'language': return s.byLanguage;
    case 'tool': return toolGroups(s.perTool);
    case 'agent': return s.byAgent;
    case 'session': return s.bySession;
    case 'transport': return s.byTransport;
    case 'flow': return [];
  }
}

const isoDay = (ms: number): string => {
  const d = new Date(ms);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
};

/**
 * The period every card that totals calls follows: the common choices as buttons, the rest
 * (other call counts, this month, 90 days, this year, 2 years, a custom range) in a list next to
 * them, and two dates for the custom range.
 */
function PeriodPicker({ period, onPeriod, range, onRange }: {
  period: SavingsPeriod; onPeriod: (p: SavingsPeriod) => void; range: { from: string; to: string }; onRange: (r: { from: string; to: string }) => void;
}) {
  const more = MORE_SAVINGS_PERIODS.includes(period);
  return (
    <div className="usage-period">
      <Segmented label="Period" value={more ? ('' as SavingsPeriod) : period} options={SAVINGS_PERIODS} render={periodLabel} onChange={onPeriod} />
      <select className={`settings-input usage-period-more${more ? ' usage-period-more--on' : ''}`} aria-label="More periods" value={more ? period : ''} onChange={(e) => e.target.value && onPeriod(e.target.value as SavingsPeriod)}>
        <option value="">More…</option>
        <optgroup label="Calls">
          {MORE_SAVINGS_PERIODS.filter((p) => latestCount(p) !== null).map((p) => <option key={p} value={p}>{periodLabel(p)}</option>)}
        </optgroup>
        <optgroup label="Time">
          {MORE_SAVINGS_PERIODS.filter((p) => latestCount(p) === null).map((p) => <option key={p} value={p}>{periodLabel(p)}</option>)}
        </optgroup>
      </select>
      {period === 'custom' && (
        <span className="usage-period-range">
          <input type="date" className="settings-input" aria-label="From" value={range.from} max={range.to} onChange={(e) => e.target.value && onRange({ ...range, from: e.target.value })} />
          <span className="hint">to</span>
          <input type="date" className="settings-input" aria-label="To" value={range.to} min={range.from} onChange={(e) => e.target.value && onRange({ ...range, to: e.target.value })} />
        </span>
      )}
    </div>
  );
}

/** One breakdown as a table; it adds up to the period's totals in the footer. */
function SavingsTable({ groups, summary, what, mono, open, link, linked, onLink }: {
  groups: SavingGroup[]; summary: CallSummary; what: string; mono: boolean; open?: ((key: string) => void) | undefined;
  /** The chart series a row belongs to; `null` when the chart is split another way. */
  link: (key: string) => string | null; linked: string | null; onLink: (key: string | null) => void;
}) {
  if (groups.length === 0) return <PageEmpty title="This ax does not split savings this way yet" />;
  return (
    <VirtualItems items={groups} what={what}>{(shown) => (
      <table className="usage-table">
        <thead>
          <tr><th scope="col">{what.charAt(0).toUpperCase() + what.slice(1)}</th><th scope="col">Calls</th><th scope="col">Sent</th><th scope="col">Without ax</th><th scope="col">Saved</th><th scope="col">Share of saved</th></tr>
        </thead>
        <tbody>
          {shown.map((g) => (
            <tr key={g.key} className={linked !== null && link(g.key) === linked ? 'usage-row--linked' : undefined}
              onMouseEnter={() => onLink(link(g.key))} onMouseLeave={() => onLink(null)}>
              <th scope="row" className={mono ? 'mono usage-group' : 'usage-group'} title={g.key}>
                {open && g.key !== 'none' && g.key !== 'other' ? <button type="button" className="link-button" onClick={() => open(g.key)}>{g.label}</button> : g.label}
              </th>
              <td className="num">{g.calls.toLocaleString(UI_LOCALE)}</td>
              <td className="num">{compact(g.sent)}</td>
              <td className="num">{compact(g.withoutAx)}</td>
              <td className="num ok-text">{compact(g.saved)}</td>
              <td className="num"><span className="usage-pct"><span className="usage-pct-bar"><span style={{ width: `${Math.round(Math.min(100, pct(g.saved, summary.saved)))}%` }} /></span>{pct(g.saved, summary.saved)}%</span></td>
            </tr>
          ))}
        </tbody>
        <tfoot>
          <tr>
            <th scope="row">All</th>
            <td className="num">{summary.countingCalls.toLocaleString(UI_LOCALE)}</td>
            <td className="num">{compact(summary.sent)}</td>
            <td className="num">{compact(summary.withoutAx)}</td>
            <td className="num ok-text">{compact(summary.saved)}</td>
            <td className="num">100%</td>
          </tr>
        </tfoot>
      </table>
    )}</VirtualItems>
  );
}

/** Tokens by direction: inbound into the agent's context, outbound from the agent. */
function FlowFacts({ summary }: { summary: CallSummary }) {
  const f = summary.flow;
  if (!f) return <PageEmpty title="This ax does not split savings this way yet" />;
  return (
    <dl className="usage-facts usage-facts--grid">
      <div><dt>Inbound without ax</dt><dd className="num">{compact(f.inboundWithoutAx)}</dd></div>
      <div><dt>Inbound with ax</dt><dd className="num">{compact(f.inboundSent)}</dd></div>
      <div><dt>Inbound saved</dt><dd className="num ok-text">{compact(f.inboundWithoutAx - f.inboundSent)} ({pct(f.inboundWithoutAx - f.inboundSent, f.inboundWithoutAx)}%)</dd></div>
      <div><dt>Outbound, the agent's requests</dt><dd className="num">{f.outboundKnownCalls > 0 ? `${compact(f.outboundRequest)} over ${f.outboundKnownCalls.toLocaleString(UI_LOCALE)} calls` : 'not kept for these calls'}</dd></div>
      <div className="usage-facts-wide"><dt>Why outbound saves nothing</dt><dd>ax saves on what the agent reads. What the agent writes (its question to ax, its own answer) is not smaller with ax, so every saving is inbound. The call log keeps the request only for newer calls.</dd></div>
    </dl>
  );
}

/** How much of the plan is used, as its vendor reports it: Claude's week, or Copilot's premium requests this month. */
interface PlanUse { label: string; usedPercentage: number; resetsAt: number | null; vendor: string }

function planUse(limits: PlanLimits | null, plan: SubscriptionPlan | null): PlanUse | null {
  if (plan?.vendor === 'copilot') {
    const q = limits?.vendors.find((v) => v.vendor === 'copilot')?.quotas.find((x) => x.quota === 'premium_interactions');
    return q && !q.unlimited && q.usedPercentage !== null && (q.entitlement ?? 0) > 0
      ? { label: 'Premium requests', usedPercentage: q.usedPercentage, resetsAt: q.resetsAt, vendor: 'GitHub' }
      : null;
  }
  const w = limits?.windows.find((x) => x.window === 'seven_day');
  return w ? { label: 'This week', usedPercentage: w.usedPercentage, resetsAt: w.resetsAt, vendor: 'Claude' } : null;
}

const vendorWord = (plan: SubscriptionPlan | null): string => (plan?.vendor === 'copilot' ? 'GitHub' : 'Claude');

/**
 * On a subscription: what you pay, the plan's use as its vendor reports it, and
 * this month's calls at API list prices, with the API budget as advice. One
 * comparison per line, so no two multiples compete.
 */
function SubscriptionBudget({ budget, plan, week, canEdit, onUndo }: {
  budget: Budget; plan: SubscriptionPlan | null; week: PlanUse | null; canEdit: boolean; onUndo: () => void;
}) {
  const m = budget.month;
  const settings = budget.settings;
  const multiple = m ? apiValueMultiple(m.spentUsd, plan) : null;
  const over = m ? overBudgetUsd(m.remainingUsd) : null;
  const tone = week ? limitTone(week.usedPercentage) : 'ok';
  return (
    <div className="budget-sub">
      <section className="budget-plan" aria-label="Plan">
        <div className="budget-plan-head">
          <span className="budget-kicker">You pay</span>
          <strong className="budget-plan-name">{plan ? plan.name : 'a subscription'}</strong>
          {plan?.monthlyUsd != null && <span className="budget-plan-price num"><strong>{budgetMoney(plan.monthlyUsd, settings)}</strong> per month</span>}
          {settings?.billingSource === 'detected' && plan && <span className="hint">found in {plan.source}</span>}
        </div>
        {week ? (
          <div className={`budget-week budget-week--${tone}`}>
            <span className="budget-kicker">{week.label}</span>
            <span className="limit-bar" aria-hidden="true"><span style={{ width: `${Math.min(100, Math.max(0, week.usedPercentage))}%` }} /></span>
            <strong className="num">{pctLabel(week.usedPercentage)}</strong>
            <span className="hint">{week.resetsAt !== null ? `resets ${new Date(week.resetsAt).toLocaleString(UI_LOCALE, { weekday: 'short', hour: '2-digit', minute: '2-digit' })}` : `according to ${week.vendor}`}</span>
          </div>
        ) : (
          <p className="hint">No reading from {vendorWord(plan)} yet. ax asks {vendorWord(plan)} for the plan's use every 10 minutes while it runs.</p>
        )}
      </section>
      {m && (
        <dl className="budget-rows">
          <div>
            <dt>Worth at API prices, this month</dt>
            <dd><strong className="num">{budgetMoney(m.spentUsd, settings)}</strong>{multiple !== null && <span className="hint"> {multiple.toLocaleString(UI_LOCALE, { maximumFractionDigits: 1 })}× the plan price</span>}</dd>
          </div>
          <div>
            <dt>Projected for the month</dt>
            <dd><strong className="num">{budgetMoney(m.projectedUsd, settings)}</strong></dd>
          </div>
          {budget.amount && (
            <div>
              <dt>API budget (advice)</dt>
              <dd>
                <span className="num">{budget.amount}</span> per month
                {budget.percentUsed !== null && <span className="hint">, {Math.round(budget.percentUsed).toLocaleString(UI_LOCALE)}% reached{over !== null ? `, ${budgetMoney(over, settings)} past it` : ''}</span>}
              </dd>
            </div>
          )}
          <div>
            <dt>Days with use</dt>
            <dd className="num">
              {m.elapsedWorkingDays} of {m.workingDays} working days
              {m.weekendDaysUsed > 0 && <span className="hint"> and {m.weekendDaysUsed} weekend {m.weekendDaysUsed === 1 ? 'day' : 'days'}</span>}
            </dd>
          </div>
        </dl>
      )}
      {m && m.resetAt !== null && (
        <p className="hint usage-reset">
          <Icon name="history" /> Counting since {when(m.resetAt)}. {budgetMoney(m.spentBeforeResetUsd, settings)} before that this month is not counted.
          {canEdit && <button type="button" className="btn btn-subtle btn-sm" onClick={onUndo}>Undo reset</button>}
        </p>
      )}
      <p className="hint">The plan price is what you pay. The API amounts are what the same calls would cost without a plan; ax never blocks a call for them.</p>
    </div>
  );
}

function BudgetMonthFigures({ budget }: { budget: Budget }) {
  const m = budget.month;
  if (!m) return null;
  const settings = budget.settings;
  const over = overBudgetUsd(m.remainingUsd);
  return (
    <dl className="usage-facts usage-facts--grid">
      <div><dt>Spent (list prices)</dt><dd className="num">{budgetMoney(m.spentUsd, settings)}</dd></div>
      <div><dt>Projected</dt><dd className="num">{budgetMoney(m.projectedUsd, settings)}</dd></div>
      {over !== null
        ? <div><dt>Over by</dt><dd className="num danger-text">{budgetMoney(over, settings)}</dd></div>
        : m.remainingUsd !== null && <div><dt>Left</dt><dd className="num">{budgetMoney(m.remainingUsd, settings)}</dd></div>}
      <div><dt>Working days</dt><dd className="num">{m.elapsedWorkingDays} of {m.workingDays}</dd></div>
      {!m.fxKnown && <div className="usage-facts-wide"><dt>Note</dt><dd>The budget is in EUR without a dollar rate, so spend is not compared with it.</dd></div>}
    </dl>
  );
}

/** Every figure's formula, folded away under the period line. */
function HowCalculated() {
  return (
    <details className="usage-how">
      <summary>How these figures are calculated</summary>
      <dl className="usage-facts">
        {HOW_CALCULATED.map(([figure, formula]) => <div key={figure}><dt>{figure}</dt><dd>{formula}</dd></div>)}
      </dl>
    </details>
  );
}

/** The latest session of Ax's own runtime (Pi). */
function SessionBlock({ economics }: { economics: Economics }) {
  const totalTokens = economics.inputTokens + economics.outputTokens;
  return (
    <div className="economics">
      <h3 className="usage-subhead">Latest Pi session{economics.sessionId ? <span className="mono hint"> {economics.sessionId.slice(0, 12)}…</span> : null}</h3>
      <dl className="usage-facts usage-facts--grid">
        <div><dt>Turns</dt><dd className="num">{economics.turns.toLocaleString(UI_LOCALE)}</dd></div>
        <div><dt>Tokens</dt><dd className="num">{compact(totalTokens)}</dd></div>
        <div><dt>Estimated cost</dt><dd className="num">{money(economics.estimatedCost, economics.currency)}</dd></div>
        {economics.potentialSaving !== null && <div><dt>Could be saved</dt><dd className="num">{money(economics.potentialSaving, economics.currency)}</dd></div>}
      </dl>
      <div className="token-split" aria-label="Token split">
        {[['input', economics.inputTokens], ['output', economics.outputTokens], ['cached', economics.cachedTokens]].map(([label, value]) => (
          <span key={label as string} className={`token-seg token-seg--${label as string}`} style={{ flexGrow: Math.max(Number(value), 0.0001) }} title={`${label as string}: ${(value as number).toLocaleString(UI_LOCALE)}`} />
        ))}
      </div>
      <p className="hint token-legend"><span className="dot dot--input" /> input {compact(economics.inputTokens)} <span className="dot dot--output" /> output {compact(economics.outputTokens)} <span className="dot dot--cached" /> cached {compact(economics.cachedTokens)}</p>
      {economics.models.length > 0 && <div className="detail-badges">{economics.models.map((m) => <Badge key={m} icon="sparkle" label={m} />)}</div>}
      {economics.toolOutput.some((t) => t.tokens > 0) && <Bars rows={economics.toolOutput.map((t) => ({ label: t.tool, value: t.tokens }))} unit="tokens" />}
    </div>
  );
}

/** The Edit budget form: amount, currency, working days, on or off. Asks before saving. */
function BudgetEditor({ budget, onClose }: { budget: Budget; onClose: () => void }) {
  const connection = useActiveConnection();
  const store = useStore();
  const toast = useToast();
  const [draft, setDraft] = useState<BudgetDraft>(() => budgetDraftFrom(budget.settings));
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const amount = money(Number(draft.monthly.trim().replace(',', '.')), draft.currency);

  const submit = (event: FormEvent) => {
    event.preventDefault();
    const problem = budgetDraftProblem(draft);
    if (problem) {
      setError(problem);
      return;
    }
    setError(null);
    setConfirming(true);
  };

  const save = async () => {
    setConfirming(false);
    setBusy(true);
    try {
      const result = await callTool(connection.id, 'ax_budget', budgetSetArgs(draft));
      if (result.isError) throw new Error(result.text || 'The environment refused the change');
      toast('ok', draft.enabled ? `Budget set to ${amount} per month.` : 'The budget check is switched off.');
      store.invalidate(['ax_budget']);
      onClose();
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Saving failed');
    } finally {
      setBusy(false);
    }
  };

  const summary = draft.enabled
    ? `Set the monthly budget of this project to ${amount} over ${draft.workingDays.trim()} working days? It is stored in the project's ax.json and applies to every agent on this project.`
    : 'Switch the budget check off for this project? The amount stays stored, and ax_budget answers allow until it is switched on again.';

  return (
    <>
      <Dialog title="Edit budget" subtitle="Stored in this project's ax.json. Prices are in USD, so a euro budget needs the dollar rate." onClose={onClose}
        footer={<FormFooter problem={error} problemRole="alert" busy={busy} onCancel={onClose} form="budget-editor" saveLabel="Save budget" />}>
        <form id="budget-editor" className="admin-form edit-form usage-budget-form" onSubmit={submit} noValidate>
          <OptionRows>
            <ToggleRow label="Check spend against a monthly budget" description="Off: the amount stays stored, and ax_budget answers allow." checked={draft.enabled} onChange={(enabled) => setDraft({ ...draft, enabled })} />
          </OptionRows>
          <FormGrid>
            <FormField id="budget-monthly" label="Monthly amount">
              <UnitInput id="budget-monthly" unit={draft.currency} inputMode="decimal" value={draft.monthly} disabled={!draft.enabled} autoFocus onChange={(e) => setDraft({ ...draft, monthly: e.target.value })} placeholder="100" />
            </FormField>
            <FormGroup label="How you pay for model calls">
              <Segmented label="Billing" value={draft.billing} options={BILLINGS} render={(b) => (b === 'subscription' ? 'Subscription' : 'API, per token')} onChange={(billing) => setDraft({ ...draft, billing })} />
            </FormGroup>
            <FormGroup label="Currency">
              <Segmented label="Currency" value={draft.currency} options={CURRENCIES} onChange={(currency) => setDraft({ ...draft, currency })} />
            </FormGroup>
            {draft.currency === 'EUR' && (
              <FormField id="budget-rate" label="USD per 1 EUR" help="Prices are in USD; this rate turns them into euros.">
                <UnitInput id="budget-rate" unit="USD" inputMode="decimal" value={draft.usdPerEur} disabled={!draft.enabled} aria-describedby="budget-rate-help" onChange={(e) => setDraft({ ...draft, usdPerEur: e.target.value })} placeholder="1.08" />
              </FormField>
            )}
            <FormField id="budget-days" label="Working days per month" help="1 to 23. The daily pace is the amount over these days.">
              <UnitInput id="budget-days" unit="days" inputMode="numeric" value={draft.workingDays} disabled={!draft.enabled} aria-describedby="budget-days-help" onChange={(e) => setDraft({ ...draft, workingDays: e.target.value })} />
            </FormField>
          </FormGrid>
          <p className="form-help">Ax never blocks a provider call. At the hard limit, ax_budget answers deny to an integration that asks.</p>
        </form>
      </Dialog>
      {confirming && <ConfirmDialog title="Change the budget?" message={summary} confirmLabel={draft.enabled ? 'Save budget' : 'Switch off'} onConfirm={() => void save()} onCancel={() => setConfirming(false)} />}
    </>
  );
}

/** The size of an element in CSS pixels, following resizes. */
function useSize<T extends HTMLElement>(): [RefObject<T | null>, { w: number; h: number }] {
  const ref = useRef<T>(null);
  const [size, setSize] = useState({ w: 640, h: 220 });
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

const PAD = { left: 46, right: 50, top: 10, bottom: 24 };

/**
 * Tokens saved (green) stacked on tokens sent (blue) per time slice, oldest on
 * the left, with the running total of saved tokens as a line on the right axis.
 * Drawn at the real pixel size so the axis text stays sharp and unstretched.
 */
/** Saved tokens stay green; each series a clearly different green or teal, "Other" grey-green. */
const SERIES_COLORS = ['#3fb950', '#a6f4b0', '#1b7c3a', '#2fc5b0', '#d2e95a', '#6f8f78'];

function SavingsChart({ buckets, split, play, linked, onLink }: { buckets: readonly SummaryBucket[]; split: ChartSplit; play: string; linked: string | null; onLink: (key: string | null) => void }) {
  const [hover, setHover] = useState<number | null>(null);
  const named = chartSeries(buckets, split);
  // An older ax sends no split: one "Saved" series.
  const series: ChartSeries[] = named.length > 0 ? named : [{ key: OTHER_SERIES, label: 'Saved', total: buckets.reduce((a, b) => a + b.saved, 0) }];
  const values = buckets.map((b) => seriesValues(b, split, series));
  const color = (i: number) => (series[i]?.key === OTHER_SERIES && series.length > 1 ? SERIES_COLORS[5]! : SERIES_COLORS[i % 5]!);
  const [box, size] = useSize<HTMLDivElement>();
  if (buckets.length === 0) return null;
  const W = size.w;
  const H = size.h;
  const plotW = W - PAD.left - PAD.right;
  const plotH = H - PAD.top - PAD.bottom;
  const left = axisTicks(Math.max(1, ...buckets.map((b) => b.saved + b.sent)));
  const leftMax = left[left.length - 1] ?? 1;
  const running = cumulativeSaved(buckets);
  const right = axisTicks(Math.max(1, running[running.length - 1] ?? 0));
  const rightMax = right[right.length - 1] ?? 1;
  const slot = plotW / buckets.length;
  const y = (v: number, max: number) => PAD.top + plotH - (v / max) * plotH;
  const first = buckets[0];
  const last = buckets[buckets.length - 1];
  const multiDay = first && last ? new Date(first.start).toDateString() !== new Date(last.end - 1).toDateString() : false;
  const label = (ms: number) => (multiDay
    ? new Date(ms).toLocaleString(UI_LOCALE, { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' })
    : new Date(ms).toLocaleTimeString(UI_LOCALE, { hour: '2-digit', minute: '2-digit' }));
  const xCount = Math.max(2, Math.min(6, Math.floor(plotW / 130)));
  const xTicks = [...new Set(Array.from({ length: xCount }, (_, k) => Math.round((k * (buckets.length - 1)) / (xCount - 1))))];
  const line = running.map((v, i) => `${i === 0 ? 'M' : 'L'}${(PAD.left + i * slot + slot / 2).toFixed(1)},${y(v, rightMax).toFixed(1)}`).join(' ');
  const shown = hover !== null ? buckets[hover] : undefined;
  const tipLeft = hover !== null ? PAD.left + hover * slot + slot / 2 : 0;

  return (
    <figure className="usage-chart">
      <div className="usage-chart-legend hint">
        {series.map((x, i) => (
          <span key={x.key} className={x.key === linked ? 'usage-legend--linked' : undefined} title={`${x.total.toLocaleString(UI_LOCALE)} saved`}
            onMouseEnter={() => onLink(x.key)} onMouseLeave={() => onLink(null)}><span className="usage-swatch" style={{ background: color(i) }} /> {x.label}</span>
        ))}
        <span><span className="usage-swatch usage-swatch--sent" /> Sent</span>
        <span className="usage-chart-legend-note">tokens per slice, left axis</span>
        <span><span className="usage-swatch usage-swatch--line" /> Saved so far</span>
        <span className="usage-chart-legend-note">running total, right axis</span>
      </div>
      <div className="usage-chart-plot" ref={box} onMouseLeave={() => { setHover(null); onLink(null); }}>
        <svg className={linked !== null ? 'usage-chart--linked' : undefined} width={W} height={H} viewBox={`0 0 ${W} ${H}`} role="img" aria-label="Tokens saved and sent per time slice, with the running total of saved tokens">
          {left.map((t) => (
            <g key={`l${t}`}>
              <line className="usage-grid-line" x1={PAD.left} x2={W - PAD.right} y1={y(t, leftMax)} y2={y(t, leftMax)} />
              <text className="usage-axis" x={PAD.left - 6} y={y(t, leftMax) + 3} textAnchor="end">{compact(t)}</text>
            </g>
          ))}
          {right.map((t) => (
            <text key={`r${t}`} className="usage-axis usage-axis--right" x={W - PAD.right + 6} y={y(t, rightMax) + 3}>{compact(t)}</text>
          ))}
          {buckets.map((b, i) => {
            const x = PAD.left + i * slot;
            const sentH = (b.sent / leftMax) * plotH;
            const base = PAD.top + plotH;
            let top = base - sentH;
            return (
              // Keyed by place, so a slice that grows is the same element and its change shows; only the
              // newest slice is marked live, as the older ones only shift along when time moves on.
              <g key={`${play}:${i}`} className={hover === i ? 'usage-bar usage-bar--on' : 'usage-bar'} style={{ '--i': i } as CSSProperties} data-live-bar={i === buckets.length - 1 ? '' : undefined}>
                <rect className="usage-bar-sent" x={x + slot * 0.18} width={slot * 0.64} y={base - sentH} height={sentH} />
                {(values[i] ?? []).map((v, k) => {
                  const h = (v / leftMax) * plotH;
                  top -= h;
                  const key = series[k]?.key ?? null;
                  return h > 0 ? <rect key={k} className={`usage-bar-saved${key !== null && key === linked ? ' usage-bar-saved--linked' : ''}`} data-series={key ?? undefined} style={{ fill: color(k) }} x={x + slot * 0.18} width={slot * 0.64} y={top} height={h} /> : null;
                })}
                <rect
                  className="usage-bar-hit"
                  x={x}
                  width={slot}
                  y={PAD.top}
                  height={plotH}
                  tabIndex={0}
                  aria-label={`${label(b.start)} to ${label(b.end)}: ${b.saved.toLocaleString(UI_LOCALE)} saved, ${b.sent.toLocaleString(UI_LOCALE)} sent, ${b.calls} calls`}
                  onMouseEnter={() => setHover(i)}
                  onMouseMove={(e) => {
                    // The segment under the pointer: the hit area lies over the whole slice.
                    const svg = e.currentTarget.ownerSVGElement;
                    if (!svg) return;
                    const py = e.clientY - svg.getBoundingClientRect().top;
                    let at = base - sentH;
                    let found: string | null = null;
                    (values[i] ?? []).forEach((v, k) => {
                      const h = (v / leftMax) * plotH;
                      if (h > 0 && py <= at && py >= at - h) found = series[k]?.key ?? null;
                      at -= h;
                    });
                    if (found !== linked) onLink(found);
                  }}
                  onFocus={() => setHover(i)}
                  onBlur={() => setHover(null)}
                />
              </g>
            );
          })}
          {/* Keyed by the period and split: a new choice draws the running total in again; a live update only moves it. */}
          <path key={play} className="usage-line chart-draw" d={line} pathLength={1} />
          <line className="usage-axis-line" x1={PAD.left} x2={W - PAD.right} y1={PAD.top + plotH} y2={PAD.top + plotH} />
          {xTicks.map((i) => {
            const b = buckets[i];
            if (!b) return null;
            const x = PAD.left + i * slot + slot / 2;
            return <text key={`x${i}`} className="usage-axis" x={x} y={H - 6} textAnchor={i === 0 ? 'start' : i === buckets.length - 1 ? 'end' : 'middle'}>{label(b.start)}</text>;
          })}
        </svg>
        {shown && hover !== null && (
          <div className={`usage-tip${tipLeft > W * 0.66 ? ' usage-tip--left' : ''}`} style={{ left: tipLeft }} role="status">
            <strong>{label(shown.start)} – {label(shown.end)}</strong>
            <span><strong>{shown.saved.toLocaleString(UI_LOCALE)}</strong> saved</span>
            {series.map((x, k) => {
              const v = values[hover]?.[k] ?? 0;
              return v > 0 ? <span key={x.key}><span className="usage-swatch" style={{ background: color(k) }} /> {x.label}: {v.toLocaleString(UI_LOCALE)}</span> : null;
            })}
            <span><span className="usage-swatch usage-swatch--sent" /> {shown.sent.toLocaleString(UI_LOCALE)} sent</span>
            <span>{shown.calls.toLocaleString(UI_LOCALE)} {shown.calls === 1 ? 'call' : 'calls'}</span>
            <span className="hint">{(running[hover] ?? 0).toLocaleString(UI_LOCALE)} saved so far</span>
          </div>
        )}
      </div>
    </figure>
  );
}
