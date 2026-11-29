import { useState } from 'react';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import { compact } from '../logModel';
import { useStore, useToast } from '../store/hooks';
import { budgetResetArgs, money, type Advice, type Budget, type MonthUsage } from '../usageModel';
import ConfirmDialog from './ConfirmDialog';

// The parts of the Usage page that show the budget reset, this month's model use and savings advice.

/** Asks, then restarts budget counting from now, or counts the whole month again. */
export function BudgetReset({ budget, undo, onClose }: { budget: Budget; undo: boolean; onClose: () => void }) {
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
export function MonthUsageBlock({ usage }: { usage: MonthUsage }) {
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

/** One piece of savings advice: what was called, what to do instead, and what it would save. */
export function AdviceItem({ item, index }: { item: Advice; index: number }) {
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
