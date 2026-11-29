import { useEffect, useMemo, useRef, useState, type FormEvent, type RefObject } from 'react';
import type { Tool } from '../api';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import {
  SAVINGS_PERIODS, axisTicks, bestSavingCall, compact, cumulativeSaved, logPageFrom, logStats, periodLabel, savedBy, savingsOverTime, savingsWindow, toolSavings,
  type SavingsBucket, type SavingsPeriod,
} from '../logModel';
import {
  adviceFrom, budgetDraftFrom, budgetDraftProblem, budgetFrom, budgetResetArgs, budgetSetArgs, economicsFrom, hasMonthUsage, hasSessionUse, meterReading, money,
  monthUsageFrom, overBudgetUsd,
  type Advice, type Budget, type BudgetCurrency, type BudgetDraft, type Economics, type MonthUsage,
} from '../usageModel';
import { useModeAllows, useNavigation, usePersistentState, useQuery, useStore, useToast } from '../store/hooks';
import { Segmented, Switch } from '../ui/Controls';
import Dialog from '../ui/Dialog';
import Icon from '../ui/Icon';
import { PageCard, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';
import '../styles/pages/environment.css';

const NO_ARGS = {};
const LOG_ARGS = { limit: 500 };
const CURRENCIES: readonly BudgetCurrency[] = ['USD', 'EUR'];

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

function Bars({ rows, unit }: { rows: { label: string; value: number; hint?: string }[]; unit: string }) {
  const max = Math.max(1, ...rows.map((r) => r.value));
  return (
    <ul className="tool-bars usage-bars">
      {rows.map((row, index) => (
        <li key={row.label} style={{ animationDelay: `${index * 30}ms` }}>
          <span className="tool-bar">
            <span className="tool-bar-name mono">{row.label}</span>
            <span className="tool-bar-track"><span style={{ width: `${Math.round((row.value / max) * 100)}%` }} /></span>
            <span className="tool-bar-num num">{compact(row.value)}</span>
            <span className="tool-bar-meta">{row.hint ?? unit}</span>
          </span>
        </li>
      ))}
    </ul>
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

/** "27 Nov, 14:05" or "14:05" when the day is today. */
function when(ms: number): string {
  const d = new Date(ms);
  const sameDay = d.toDateString() === new Date().toDateString();
  return sameDay
    ? d.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' })
    : d.toLocaleString(undefined, { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
}

const pct = (part: number, whole: number) => (whole > 0 ? Math.round((part / whole) * 100) : 0);

/**
 * Budget, token savings, token use, the busiest tools and savings advice, as
 * one dashboard that fits the screen; each card scrolls on its own.
 */
export function UsagePage({ tools }: { tools: readonly Tool[] }) {
  const nav = useNavigation();
  const has = (name: string) => tools.some((t) => t.name === name);
  const proMode = useModeAllows('pro');
  const budgetQ = useQuery('ax_budget', has('ax_budget') ? NO_ARGS : null, { refreshMs: 60_000 });
  const costQ = useQuery(has('ax_cost') ? 'ax_cost' : 'ax_tool_economics', has('ax_cost') || has('ax_tool_economics') ? NO_ARGS : null, { refreshMs: 60_000 });
  const adviceQ = useQuery('ax_optimization_advice', has('ax_optimization_advice') ? NO_ARGS : null, { refreshMs: 120_000 });
  const logsQ = useQuery('ax_logs', has('ax_logs') ? LOG_ARGS : null, { refreshMs: 30_000 });
  const [storedPeriod, setPeriod] = usePersistentState<SavingsPeriod>('usage:savings-period', 'latest-500');
  const period: SavingsPeriod = SAVINGS_PERIODS.includes(storedPeriod) ? storedPeriod : 'latest-500';
  const [editing, setEditing] = useState(false);
  const [resetting, setResetting] = useState<'reset' | 'undo' | null>(null);

  const budget = budgetQ.result ? budgetFrom(budgetQ.result.structuredContent, budgetQ.result.text) : null;
  const economics = costQ.result ? economicsFrom(costQ.result.structuredContent) : null;
  const monthUsage = costQ.result ? monthUsageFrom(costQ.result.structuredContent) : null;
  const budgetReading = budget?.percentUsed != null ? meterReading(budget.percentUsed) : null;
  const advice = adviceQ.result ? adviceFrom(adviceQ.result.structuredContent) : null;
  const page = useMemo(() => logPageFrom(logsQ.result?.structuredContent), [logsQ.result]);
  const entries = useMemo(() => page?.entries ?? [], [page]);
  const scope = useMemo(() => savingsWindow(entries, period, Date.now(), page?.nextBefore != null), [entries, period, page]);
  const saving = useMemo(() => logStats(scope.entries), [scope]);
  const perTool = useMemo(() => toolSavings(scope.entries), [scope]);
  const best = useMemo(() => bestSavingCall(scope.entries), [scope]);
  const timeline = useMemo(() => savingsOverTime(scope.entries, 24), [scope]);
  const savers = useMemo(() => scope.entries.filter((e) => savedBy(e) > 0).map(savedBy).sort((a, b) => a - b), [scope]);
  // ax_budget is offered to admin keys only; an older server cannot store a budget.
  const canEditBudget = proMode && has('ax_budget') && budget?.settings != null;
  const logs = has('ax_logs');

  const span = scope.from !== null && scope.to !== null
    ? `${period === 'latest-100' || period === 'latest-500' ? `Latest ${scope.entries.length.toLocaleString()} calls` : `${periodLabel(period)}: ${scope.entries.length.toLocaleString()} calls`}, from ${when(scope.from)} to ${when(scope.to)}`
    : 'No calls in this period';
  const avgPerCall = saving.eligibleCalls > 0 ? Math.round(saving.saved / saving.eligibleCalls) : 0;
  const median = savers.length ? savers[Math.floor(savers.length / 2)] ?? 0 : 0;

  return (
    <PageShell className="page--wide page--fill usage-dash">
      <PageHero
        eyebrow="Activity"
        title="Usage"
        subtitle="Budget, tokens and what the graph saved agents from reading. Every card scrolls on its own."
        actions={logs ? (
          <>
            <Segmented label="Savings period" value={period} options={SAVINGS_PERIODS} render={periodLabel} onChange={setPeriod} />
            <button type="button" className="btn btn-subtle btn-sm" onClick={() => nav.go('activity-logs')}>Call log <Icon name="arrow-right" /></button>
          </>
        ) : undefined}
      />

      {logs && (
        <>
          <div className="env-hero usage-hero" role="group" aria-label="Savings in numbers">
            <Tile index={0} icon="pass" tone="ok" value={compact(saving.saved)} label="tokens saved" hint={`${pct(saving.saved, saving.withoutAx)}% of ${compact(saving.withoutAx)} without ax`} />
            <Tile index={1} icon="output" value={compact(saving.eligibleTokens)} label="actually sent" hint={`by ${saving.eligibleCalls.toLocaleString()} calls that count`} />
            <Tile index={2} icon="graph" value={compact(avgPerCall)} label="saved per call" hint={`median ${compact(median)} of the calls that saved`} />
            <Tile index={3} icon="files" value={compact(saving.filesAvoided)} label="file reads avoided" hint="files an agent would have opened" />
            <Tile index={4} icon="pie-chart" value={`${pct(savers.length, scope.entries.length)}%`} label="calls that save" hint={`${savers.length.toLocaleString()} of ${scope.entries.length.toLocaleString()} calls`} />
            <Tile
              index={5}
              icon="credit-card"
              tone={budgetReading && budgetReading.tone !== 'ok' ? budgetReading.tone : undefined}
              value={budgetReading ? budgetReading.value : '–'}
              label={budgetReading && budgetReading.label !== 'used' ? budgetReading.label : 'budget used'}
              hint={budget?.amount ? `${budget.percentUsed != null ? `${Math.round(budget.percentUsed)}% ` : ''}of ${budget.amount} this month` : 'no monthly budget set'}
            />
          </div>
          <p className="usage-span">
            <Icon name="clock" /> {span}.
            {scope.truncated && <span className="usage-warn"> Only the latest {entries.length.toLocaleString()} calls are loaded, so older calls in this period are missing.</span>}
            <span className="hint"> A saving is what reading the files would have cost minus what the graph answer sent; each period counts from its first call, nothing is reset.</span>
          </p>
        </>
      )}

      <div className={`usage-board${logs ? '' : ' usage-board--nolog'}`}>
        {logs && (
          <PageCard title="Tokens over time" description="Saved and sent per time slice, and the running total of saved tokens." className="usage-a-chart">
            <div className="card-body usage-chart-body">
              {logsQ.loading ? <Skeleton lines={5} /> : scope.entries.length === 0 ? <PageEmpty title="No calls in this period" /> : <SavingsChart buckets={timeline} />}
            </div>
          </PageCard>
        )}

        {logs && (
          <PageCard title="Savings per tool" description="Only calls that count toward savings." className="usage-a-tools">
            <div className="card-body usage-scroll">
              {logsQ.loading ? <Skeleton lines={5} /> : perTool.length === 0 ? (
                <PageEmpty title="No savings measured in this period"><span className="hint">Savings are counted for graph answers that replace reading files, such as explore, node and search.</span></PageEmpty>
              ) : (
                <table className="usage-table">
                  <thead>
                    <tr><th scope="col">Tool</th><th scope="col">Calls</th><th scope="col">Sent</th><th scope="col">Without ax</th><th scope="col">Saved</th><th scope="col">% saved</th></tr>
                  </thead>
                  <tbody>
                    {perTool.map((t) => (
                      <tr key={t.tool}>
                        <th scope="row" className="mono">{t.tool}</th>
                        <td className="num">{t.calls.toLocaleString()}</td>
                        <td className="num">{compact(t.sent)}</td>
                        <td className="num">{compact(t.withoutAx)}</td>
                        <td className="num ok-text">{compact(t.saved)}</td>
                        <td className="num"><span className="usage-pct"><span className="usage-pct-bar"><span style={{ width: `${Math.round(Math.min(100, t.percent))}%` }} /></span>{Math.round(t.percent)}%</span></td>
                      </tr>
                    ))}
                  </tbody>
                  <tfoot>
                    <tr>
                      <th scope="row">All</th>
                      <td className="num">{saving.eligibleCalls.toLocaleString()}</td>
                      <td className="num">{compact(saving.eligibleTokens)}</td>
                      <td className="num">{compact(saving.withoutAx)}</td>
                      <td className="num ok-text">{compact(saving.saved)}</td>
                      <td className="num">{pct(saving.saved, saving.withoutAx)}%</td>
                    </tr>
                  </tfoot>
                </table>
              )}
            </div>
          </PageCard>
        )}

        {logs && (
          <PageCard title="Savings detail" description="The calls behind the figures." className="usage-a-detail">
            <div className="card-body usage-scroll">
              {logsQ.loading ? <Skeleton lines={4} /> : !best ? <PageEmpty title="Nothing saved in this period" /> : (
                <dl className="usage-facts">
                  <div><dt>Best single call</dt><dd><span className="mono">{best.entry.tool}</span> saved <strong className="num">{best.saved.toLocaleString()}</strong> tokens at {when(best.entry.at)}{best.entry.counterfactualFiles ? `, ${best.entry.counterfactualFiles.toLocaleString()} files not read` : ''}</dd></div>
                  <div><dt>Saved per call</dt><dd><strong className="num">{avgPerCall.toLocaleString()}</strong> on average, <strong className="num">{median.toLocaleString()}</strong> median</dd></div>
                  <div><dt>Most saved by</dt><dd><span className="mono">{perTool[0]?.tool ?? '–'}</span>, {pct(perTool[0]?.saved ?? 0, saving.saved)}% of all savings</dd></div>
                  <div><dt>Share saved</dt><dd><strong className="num">{pct(saving.saved, saving.withoutAx)}%</strong> of {compact(saving.withoutAx)} tokens an agent would have read</dd></div>
                  <div><dt>Errors</dt><dd>{saving.errors.toLocaleString()} of {saving.calls.toLocaleString()} calls failed</dd></div>
                </dl>
              )}
            </div>
          </PageCard>
        )}

        {has('ax_budget') && (
          <PageCard
            title="Budget"
            description="This month's model spend recorded on this machine, against this project's budget."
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
                <div className="usage-budget-body">
                  {budget.percentUsed !== null ? <Meter percent={budget.percentUsed} /> : <Icon name="credit-card" className="budget-icon" />}
                  <div className="budget-text">
                    <div className="detail-badges">
                      <Badge icon={budget.decision === 'allow' ? 'pass' : budget.decision === 'deny' ? 'error' : 'warning'} label={budget.decision} tone={budget.decision === 'allow' ? 'ok' : budget.decision === 'deny' ? 'danger' : 'warn'} />
                      <Badge icon={budget.enforced ? 'lock' : 'unlock'} label={budget.enforced ? 'enforced' : 'advice only'} />
                      {budget.settings && !budget.settings.enabled && <Badge icon="info" label="no budget set" />}
                    </div>
                    {budget.amount && <p className="budget-amount">Budget <strong>{budget.amount}</strong> per month</p>}
                    <BudgetMonthFigures budget={budget} />
                    {budget.month && budget.month.resetAt !== null && (
                      <p className="hint usage-reset">
                        <Icon name="history" /> Counting since {when(budget.month.resetAt)}. {money(budget.month.spentBeforeResetUsd, 'USD')} spent before that this month is not counted.
                        {canEditBudget && <button type="button" className="btn btn-subtle btn-sm" onClick={() => setResetting('undo')}>Undo reset</button>}
                      </p>
                    )}
                  </div>
                </div>
              )}
              {budget?.note && <p className="hint usage-note">{budget.note}</p>}
            </div>
          </PageCard>
        )}

        {(has('ax_cost') || has('ax_tool_economics')) && (
          <PageCard title="Tokens and cost" description={hasMonthUsage(monthUsage) ? 'This month, from the model calls recorded on this machine.' : 'Model calls recorded on this machine.'} className="usage-a-cost">
            <div className="card-body usage-scroll">
              {costQ.loading ? <Skeleton lines={5} /> : !hasMonthUsage(monthUsage) && !hasSessionUse(economics) ? (
                <PageEmpty title="No model use recorded this month">
                  <span className="hint">Tokens and cost come from the agent transcripts (Claude Code, Cursor and others) that Ax imports on the machine it runs on. Calls to Ax itself are in the call log.</span>
                </PageEmpty>
              ) : (
                <>
                  {monthUsage && hasMonthUsage(monthUsage) && <MonthUsageBlock usage={monthUsage} />}
                  {economics && hasSessionUse(economics) && <SessionBlock economics={economics} />}
                </>
              )}
            </div>
          </PageCard>
        )}

        {logs && (
          <PageCard title="Busiest tools" description={`Calls in this period, of the latest ${entries.length.toLocaleString()} loaded.`} className="usage-a-busy">
            <div className="card-body usage-scroll">
              {logsQ.loading ? <Skeleton lines={5} /> : saving.tools.length === 0 ? <PageEmpty title="No calls yet" /> : (
                <Bars rows={saving.tools.slice(0, 12).map((t) => ({ label: t.tool, value: t.calls, hint: `${compact(t.tokens)} tok` }))} unit="calls" />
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

/** Month-to-date spend next to the budget, in USD as the prices are. */
function BudgetMonthFigures({ budget }: { budget: Budget }) {
  const m = budget.month;
  if (!m) return null;
  const over = overBudgetUsd(m.remainingUsd);
  return (
    <dl className="usage-facts usage-facts--grid">
      <div><dt>Spent</dt><dd className="num">{money(m.spentUsd, 'USD')}</dd></div>
      <div><dt>Projected</dt><dd className="num">{money(m.projectedUsd, 'USD')}</dd></div>
      {over !== null
        ? <div><dt>Over by</dt><dd className="num danger-text">{money(over, 'USD')}</dd></div>
        : m.remainingUsd !== null && <div><dt>Left</dt><dd className="num">{money(m.remainingUsd, 'USD')}</dd></div>}
      <div><dt>Working days</dt><dd className="num">{m.elapsedWorkingDays} of {m.workingDays}</dd></div>
      {!m.fxKnown && <div className="usage-facts-wide"><dt>Note</dt><dd>The budget is in EUR without a dollar rate, so spend is not compared with it.</dd></div>}
    </dl>
  );
}

/** Asks, then restarts budget counting from now, or counts the whole month again. */
function BudgetReset({ budget, undo, onClose }: { budget: Budget; undo: boolean; onClose: () => void }) {
  const connection = useActiveConnection();
  const store = useStore();
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const month = budget.month;
  const spent = money(month?.spentUsd ?? 0, 'USD');
  const before = money(month?.spentBeforeResetUsd ?? 0, 'USD');

  const run = async () => {
    if (busy) return;
    setBusy(true);
    try {
      const result = await callTool(connection.id, 'ax_budget', budgetResetArgs(undo));
      if (result.isError) throw new Error(result.text || 'The environment refused the change');
      toast('ok', undo ? 'The whole month counts against the budget again.' : 'Budget counting restarted from now.');
      store.invalidate(['ax_budget']);
    } catch (e) {
      toast('err', e instanceof Error ? e.message : 'The reset failed');
    } finally {
      onClose();
    }
  };

  return undo ? (
    <ConfirmDialog
      title="Undo the budget reset?"
      message={`The whole month counts against the budget again, including the ${before} spent before the reset.`}
      confirmLabel="Undo reset"
      onConfirm={() => void run()}
      onCancel={onClose}
    />
  ) : (
    <ConfirmDialog
      title="Reset the budget?"
      message={`Counting against the budget${budget.amount ? ` of ${budget.amount}` : ''} restarts from now. The ${spent} spent so far this month stops counting. Nothing is deleted: usage and cost reports keep every call, and you can undo the reset.`}
      confirmLabel="Reset budget"
      onConfirm={() => void run()}
      onCancel={onClose}
    />
  );
}

const SPLIT: readonly (readonly [key: 'input' | 'output' | 'cacheRead' | 'cacheWrite', css: string, label: string])[] = [
  ['input', 'input', 'input'],
  ['output', 'output', 'output'],
  ['cacheRead', 'cached', 'cache read'],
  ['cacheWrite', 'cache-write', 'cache write'],
];

/** This month's model calls, tokens and cost, with the cost per model. */
function MonthUsageBlock({ usage }: { usage: MonthUsage }) {
  const maxCost = Math.max(0, ...usage.models.map((m) => m.cost));
  return (
    <div className="economics">
      <dl className="usage-facts usage-facts--grid">
        <div><dt>Model calls</dt><dd className="num">{usage.events.toLocaleString()}</dd></div>
        <div><dt>Tokens</dt><dd className="num">{compact(usage.totalTokens)}</dd></div>
        <div><dt>Estimated cost</dt><dd className="num">{money(usage.cost, usage.currency)}</dd></div>
        {usage.unpricedEvents > 0 && <div><dt>Without a price</dt><dd className="num">{usage.unpricedEvents.toLocaleString()} {usage.unpricedEvents === 1 ? 'call' : 'calls'}</dd></div>}
      </dl>
      {usage.totalTokens > 0 && (
        <>
          <div className="token-split" role="img" aria-label={`Token split: ${SPLIT.map(([key, , label]) => `${label} ${(usage.tokens[key] ?? 0).toLocaleString()}`).join(', ')}`}>
            {SPLIT.map(([key, css, label]) => (
              <span key={key} className={`token-seg token-seg--${css}`} style={{ flexGrow: Math.max(usage.tokens[key] ?? 0, 0.0001) }} title={`${label}: ${usage.tokens[key] === null ? 'not recorded' : (usage.tokens[key] ?? 0).toLocaleString()}`} />
            ))}
          </div>
          <p className="hint token-legend">
            {SPLIT.map(([key, css, label]) => (
              <span key={key}><span className={`dot dot--${css}`} /> {label} {usage.tokens[key] === null ? '–' : compact(usage.tokens[key] ?? 0)} </span>
            ))}
          </p>
        </>
      )}
      {usage.models.length > 0 && (
        <ul className="tool-bars usage-bars" aria-label="Cost per model">
          {usage.models.map((m, index) => (
            <li key={m.model} style={{ animationDelay: `${index * 30}ms` }}>
              <span className="tool-bar">
                <span className="tool-bar-name mono">{m.model}</span>
                <span className="tool-bar-track"><span style={{ width: `${maxCost > 0 ? Math.round((m.cost / maxCost) * 100) : 0}%` }} /></span>
                <span className="tool-bar-num num">{money(m.cost, usage.currency)}</span>
                <span className="tool-bar-meta">{m.unpricedEvents > 0 ? `${m.unpricedEvents.toLocaleString()} unpriced` : ''}</span>
              </span>
            </li>
          ))}
        </ul>
      )}
      {usage.sessionsMerged > 0 && <p className="hint">Includes {usage.sessionsMerged.toLocaleString()} imported {usage.sessionsMerged === 1 ? 'session' : 'sessions'} without priced calls of their own.</p>}
    </div>
  );
}

/** The latest session of Ax's own runtime (Pi). */
function SessionBlock({ economics }: { economics: Economics }) {
  const totalTokens = economics.inputTokens + economics.outputTokens;
  return (
    <div className="economics">
      <h3 className="usage-subhead">Latest Pi session{economics.sessionId ? <span className="mono hint"> {economics.sessionId.slice(0, 12)}…</span> : null}</h3>
      <dl className="usage-facts usage-facts--grid">
        <div><dt>Turns</dt><dd className="num">{economics.turns.toLocaleString()}</dd></div>
        <div><dt>Tokens</dt><dd className="num">{compact(totalTokens)}</dd></div>
        <div><dt>Estimated cost</dt><dd className="num">{money(economics.estimatedCost, economics.currency)}</dd></div>
        {economics.potentialSaving !== null && <div><dt>Could be saved</dt><dd className="num">{money(economics.potentialSaving, economics.currency)}</dd></div>}
      </dl>
      <div className="token-split" aria-label="Token split">
        {[['input', economics.inputTokens], ['output', economics.outputTokens], ['cached', economics.cachedTokens]].map(([label, value]) => (
          <span key={label as string} className={`token-seg token-seg--${label as string}`} style={{ flexGrow: Math.max(Number(value), 0.0001) }} title={`${label as string}: ${(value as number).toLocaleString()}`} />
        ))}
      </div>
      <p className="hint token-legend"><span className="dot dot--input" /> input {compact(economics.inputTokens)} <span className="dot dot--output" /> output {compact(economics.outputTokens)} <span className="dot dot--cached" /> cached {compact(economics.cachedTokens)}</p>
      {economics.models.length > 0 && <div className="detail-badges">{economics.models.map((m) => <Badge key={m} icon="sparkle" label={m} />)}</div>}
      {economics.toolOutput.some((t) => t.tokens > 0) && <Bars rows={economics.toolOutput.map((t) => ({ label: t.tool, value: t.tokens }))} unit="tokens" />}
    </div>
  );
}

/** One piece of savings advice: what was called, what to do instead, and what it would save. */
function AdviceItem({ item, index }: { item: Advice; index: number }) {
  return (
    <li className="advice" style={{ animationDelay: `${index * 40}ms` }}>
      <span className="advice-head">
        <span className="mono advice-tool">{item.label}</span>
        {item.alternative && item.alternative !== item.label && <span className="hint">→ <span className="mono">{item.alternative}</span></span>}
      </span>
      {item.advice && <span className="advice-text">{item.advice}</span>}
      <span className="advice-figures">
        <span><strong className="num">{compact(item.calls)}</strong> {item.calls === 1 ? 'call' : 'calls'}</span>
        {item.measured ? (
          <>
            <span><strong className="num">{compact(item.tokens)}</strong> tokens</span>
            <span className={item.avoidableTokens > 0 ? 'ok-text' : 'hint'}><strong className="num">{compact(item.avoidableTokens)}</strong> avoidable{item.reductionPercent > 0 ? ` (${Math.round(item.reductionPercent)}%)` : ''}</span>
          </>
        ) : <span className="hint">size not measured</span>}
      </span>
    </li>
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
      <Dialog title="Edit budget" subtitle="Stored in this project's ax.json. Prices are in USD, so a euro budget needs the dollar rate." onClose={onClose}>
        <form className="admin-form edit-form usage-budget-form" onSubmit={submit} noValidate>
          {error && <div className="settings-toast settings-toast--err" role="alert">{error}</div>}
          <div className="admin-field usage-budget-switch">
            <span className="admin-field-label">Check spend against a monthly budget</span>
            <Switch checked={draft.enabled} label="Check spend against a monthly budget" onChange={(enabled) => setDraft({ ...draft, enabled })} />
          </div>
          <div className="edit-grid">
            <div className="admin-field">
              <label htmlFor="budget-monthly">Monthly amount</label>
              <input id="budget-monthly" className="settings-input" inputMode="decimal" value={draft.monthly} disabled={!draft.enabled} autoFocus onChange={(e) => setDraft({ ...draft, monthly: e.target.value })} placeholder="100" />
            </div>
            <div className="admin-field">
              <span className="admin-field-label">Currency</span>
              <Segmented label="Currency" value={draft.currency} options={CURRENCIES} onChange={(currency) => setDraft({ ...draft, currency })} />
            </div>
          </div>
          <div className="edit-grid">
            {draft.currency === 'EUR' && (
              <div className="admin-field">
                <label htmlFor="budget-rate">USD per 1 EUR</label>
                <input id="budget-rate" className="settings-input" inputMode="decimal" value={draft.usdPerEur} disabled={!draft.enabled} onChange={(e) => setDraft({ ...draft, usdPerEur: e.target.value })} placeholder="1.08" />
              </div>
            )}
            <div className="admin-field">
              <label htmlFor="budget-days">Working days per month <span className="admin-field-hint">(1 to 23)</span></label>
              <input id="budget-days" className="settings-input" inputMode="numeric" value={draft.workingDays} disabled={!draft.enabled} onChange={(e) => setDraft({ ...draft, workingDays: e.target.value })} />
            </div>
          </div>
          <p className="hint">Ax never blocks a provider call. At the hard limit, ax_budget answers deny to an integration that asks.</p>
          <div className="admin-actions admin-actions--end">
            <button type="button" className="btn btn-subtle" onClick={onClose}>Cancel</button>
            <button type="submit" className="btn" disabled={busy}>{busy ? 'Saving…' : 'Save budget'}</button>
          </div>
        </form>
      </Dialog>
      {confirming && <ConfirmDialog title="Change the budget?" message={summary} confirmLabel={draft.enabled ? 'Save budget' : 'Switch off'} onConfirm={() => void save()} onCancel={() => setConfirming(false)} />}
    </>
  );
}

/** The size of an element in CSS pixels, following resizes. */
function useSize<T extends HTMLElement>(): [RefObject<T>, { w: number; h: number }] {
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
function SavingsChart({ buckets }: { buckets: readonly SavingsBucket[] }) {
  const [hover, setHover] = useState<number | null>(null);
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
    ? new Date(ms).toLocaleString(undefined, { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' })
    : new Date(ms).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' }));
  const xCount = Math.max(2, Math.min(6, Math.floor(plotW / 130)));
  const xTicks = [...new Set(Array.from({ length: xCount }, (_, k) => Math.round((k * (buckets.length - 1)) / (xCount - 1))))];
  const line = running.map((v, i) => `${i === 0 ? 'M' : 'L'}${(PAD.left + i * slot + slot / 2).toFixed(1)},${y(v, rightMax).toFixed(1)}`).join(' ');
  const shown = hover !== null ? buckets[hover] : undefined;
  const tipLeft = hover !== null ? PAD.left + hover * slot + slot / 2 : 0;

  return (
    <figure className="usage-chart">
      <div className="usage-chart-legend hint">
        <span><span className="usage-swatch usage-swatch--saved" /> Saved</span>
        <span><span className="usage-swatch usage-swatch--sent" /> Sent</span>
        <span className="usage-chart-legend-note">tokens per slice, left axis</span>
        <span><span className="usage-swatch usage-swatch--line" /> Saved so far</span>
        <span className="usage-chart-legend-note">running total, right axis</span>
      </div>
      <div className="usage-chart-plot" ref={box} onMouseLeave={() => setHover(null)}>
        <svg width={W} height={H} viewBox={`0 0 ${W} ${H}`} role="img" aria-label="Tokens saved and sent per time slice, with the running total of saved tokens">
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
            const savedH = (b.saved / leftMax) * plotH;
            const base = PAD.top + plotH;
            return (
              <g key={b.start} className={hover === i ? 'usage-bar usage-bar--on' : 'usage-bar'}>
                <rect className="usage-bar-sent" x={x + slot * 0.18} width={slot * 0.64} y={base - sentH} height={sentH} />
                <rect className="usage-bar-saved" x={x + slot * 0.18} width={slot * 0.64} y={base - sentH - savedH} height={savedH} />
                <rect
                  className="usage-bar-hit"
                  x={x}
                  width={slot}
                  y={PAD.top}
                  height={plotH}
                  tabIndex={0}
                  aria-label={`${label(b.start)} to ${label(b.end)}: ${b.saved.toLocaleString()} saved, ${b.sent.toLocaleString()} sent, ${b.calls} calls`}
                  onMouseEnter={() => setHover(i)}
                  onFocus={() => setHover(i)}
                  onBlur={() => setHover(null)}
                />
              </g>
            );
          })}
          <path className="usage-line" d={line} />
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
            <span><span className="usage-swatch usage-swatch--saved" /> {shown.saved.toLocaleString()} saved</span>
            <span><span className="usage-swatch usage-swatch--sent" /> {shown.sent.toLocaleString()} sent</span>
            <span>{shown.calls.toLocaleString()} {shown.calls === 1 ? 'call' : 'calls'}</span>
            <span className="hint">{(running[hover] ?? 0).toLocaleString()} saved so far</span>
          </div>
        )}
      </div>
    </figure>
  );
}
