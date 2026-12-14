import { useState } from 'react';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import { compact } from '../logModel';
import { useStore, useToast } from '../store/hooks';
import {
  IMPORT_NOW_ARGS, agentName, budgetMoney, budgetResetArgs, money, noSavingsReason, sourceFinding,
  type Advice, type Budget, type BudgetSettings, type ImportStatus, type MonthSavings, type MonthUsage,
} from '../usageModel';
import Icon from '../ui/Icon';
import ConfirmDialog from './ConfirmDialog';
import { VirtualItems } from '../ui/VirtualList';
import { UI_LOCALE } from '../locale.ts';

// The parts of the Usage page that show the budget reset, this month's model use and savings advice.

/** Asks, then restarts budget counting from now, or counts the whole month again. */
export function BudgetReset({ budget, undo, onClose }: { budget: Budget; undo: boolean; onClose: () => void }) {
  const connection = useActiveConnection();
  const store = useStore();
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const month = budget.month;
  const spent = budgetMoney(month?.spentUsd ?? 0, budget.settings);
  const before = budgetMoney(month?.spentBeforeResetUsd ?? 0, budget.settings);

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
        <div><dt>Model calls</dt><dd className="num">{usage.events.toLocaleString(UI_LOCALE)}</dd></div>
        <div><dt>Tokens</dt><dd className="num">{compact(usage.totalTokens)}</dd></div>
        <div><dt>At API list prices</dt><dd className="num">{money(usage.cost, usage.currency)}</dd></div>
        {usage.unpricedEvents > 0 && <div><dt>Without a price</dt><dd className="num">{usage.unpricedEvents.toLocaleString(UI_LOCALE)} {usage.unpricedEvents === 1 ? 'call' : 'calls'}</dd></div>}
      </dl>
      {usage.totalTokens > 0 && (
        <>
          <div className="token-split" role="img" aria-label={`Token split: ${SPLIT.map(([key, , label]) => `${label} ${(usage.tokens[key] ?? 0).toLocaleString(UI_LOCALE)}`).join(', ')}`}>
            {SPLIT.map(([key, css, label]) => (
              <span key={key} className={`token-seg token-seg--${css}`} style={{ flexGrow: Math.max(usage.tokens[key] ?? 0, 0.0001) }} title={`${label}: ${usage.tokens[key] === null ? 'not recorded' : (usage.tokens[key] ?? 0).toLocaleString(UI_LOCALE)}`} />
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
        <VirtualItems items={usage.models} what="models">{(shown) => (<ul className="tool-bars usage-bars" aria-label="Cost per model">
          {shown.map((m, index) => (
            <li key={m.model} style={{ animationDelay: `${index * 30}ms` }}>
              <span className="tool-bar">
                <span className="tool-bar-name mono">{m.model}</span>
                <span className="tool-bar-track"><span style={{ width: `${maxCost > 0 ? Math.round((m.cost / maxCost) * 100) : 0}%` }} /></span>
                <span className="tool-bar-num num">{money(m.cost, usage.currency)}</span>
                <span className="tool-bar-meta">{m.unpricedEvents > 0 ? `${m.unpricedEvents.toLocaleString(UI_LOCALE)} unpriced` : ''}</span>
              </span>
            </li>
          ))}
        </ul>)}</VirtualItems>
      )}
      {usage.sessionsMerged > 0 && <p className="hint">Includes {usage.sessionsMerged.toLocaleString(UI_LOCALE)} imported {usage.sessionsMerged === 1 ? 'session' : 'sessions'} without priced calls of their own.</p>}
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

/** Reads the agent transcripts now, then reloads the figures that come from them. */
export function ImportNow({ tool, running }: { tool: string; running: boolean }) {
  const connection = useActiveConnection();
  const store = useStore();
  const toast = useToast();
  const [busy, setBusy] = useState(false);

  const run = async () => {
    if (busy) return;
    setBusy(true);
    try {
      const result = await callTool(connection.id, tool, IMPORT_NOW_ARGS);
      if (result.isError) throw new Error(result.text || 'The environment refused the import');
      toast('ok', 'Transcripts read. The figures are up to date.');
      store.invalidate([tool, 'ax_budget']);
    } catch (e) {
      toast('err', e instanceof Error ? e.message : 'The import failed');
    } finally {
      setBusy(false);
    }
  };

  const working = busy || running;
  return (
    <button type="button" className="btn btn-subtle btn-sm" disabled={working} aria-busy={working} onClick={() => void run()}>
      <Icon name="refresh" /> {working ? 'Importing…' : 'Import now'}
    </button>
  );
}

/** Where the model use comes from: every transcript folder and what the last import found in it. */
export function TranscriptSources({ status, when }: { status: ImportStatus; when: (ms: number) => string }) {
  return (
    <div className="usage-sources">
      <h3 className="usage-subhead">Where this comes from</h3>
      {status.state === 'failed' && <p className="usage-warn" role="alert">The last import failed: {status.error || 'no reason given'}</p>}
      {status.state === 'running' && <p className="hint" role="status">Reading the transcripts. This card reloads when it is done.</p>}
      {status.sources.length > 0 && (
        <VirtualItems items={status.sources} what="sources">{(shown) => (<ul className="usage-source-list">
          {shown.map((source) => (
            <li key={`${source.agent}:${source.dir}`}>
              <Icon name={source.exists && source.transcripts > 0 ? 'pass' : 'warning'} className={source.exists && source.transcripts > 0 ? 'ok-text' : ''} />
              <span>
                <strong>{agentName(source.agent)}</strong>: {sourceFinding(source)}
                {source.dir && <span className="mono usage-source-dir">{source.dir}</span>}
              </span>
            </li>
          ))}
        </ul>)}</VirtualItems>
      )}
      <p className="hint">
        {status.at !== null ? `Last read ${when(status.at)}. ` : status.state === 'running' ? '' : 'Not read yet. '}
        Ax reads these folders by itself, at most once per 5 minutes. Other agents are not read.
      </p>
    </div>
  );
}

/** Why this month shows no savings, as one line under the figures. Nothing when there are savings. */
export function NoSavingsNote({ savings }: { savings: MonthSavings }) {
  const reason = noSavingsReason(savings);
  if (!reason) return null;
  return (
    <p className="usage-why" role="note">
      <Icon name="info" />
      <span>
        <strong>No savings this month.</strong> {reason}
        {savings.calls > 0 && <> Savings count when the agent asks the graph (<span className="mono">ax_explore</span>, <span className="mono">ax_node</span>, <span className="mono">ax_search</span>, or <span className="mono">ax explore</span> on the command line) instead of reading files. <span className="mono">ax_preflight</span> alone saves nothing.</>}
      </span>
    </p>
  );
}

/** What the graph saved this project this month, in tokens and in money. */
export function MonthSavingsFacts({ savings, settings }: { savings: MonthSavings; settings: BudgetSettings | null }) {
  return (
    <dl className="usage-facts">
      <div>
        <dt>This month, this project</dt>
        <dd>
          <strong className="num ok-text">{compact(savings.tokensSaved)}</strong> tokens saved, worth{' '}
          <strong className="num" title={savings.referenceModel ? `At the input price of ${savings.referenceModel}` : undefined}>{budgetMoney(savings.costSavedUsd, settings)}</strong>
          {savings.referenceModel ? ` at the input price of ${savings.referenceModel}` : ''}
        </dd>
      </div>
      <div>
        <dt>Asked the graph</dt>
        <dd><strong className="num">{savings.graphCalls.toLocaleString(UI_LOCALE)}</strong> of {savings.calls.toLocaleString(UI_LOCALE)} calls this month, {savings.cliCalls.toLocaleString(UI_LOCALE)} over the command line</dd>
      </div>
    </dl>
  );
}
