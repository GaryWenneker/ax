import { useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import Badge from '../components/Badge';
import JsonTree from '../components/JsonTree';
import Markdown from '../components/Markdown';
import { INSIGHTS_ARGS, insightsFrom } from '../architectureModel';
import { exploreFrom, kindIcon, plainQuestion, rememberQuestion, shortName, suggestionsFrom, type ExploreAnswer, type ExploreEntry, type Neighbor } from '../exploreModel';
import { useModeAllows, useNavigation, usePersistentState, useQuery } from '../store/hooks';
import Icon from '../ui/Icon';
import { PageCard, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';
import '../styles/pages/insight.css';
import { CopyCode, useLanguageReady } from '../components/Code';
import { highlightLine } from '../graph/sourceHighlight';
import { languageFromPath } from '../searchModel';
import { VirtualItems } from '../ui/VirtualList';

const SOURCE_PREVIEW = 14;
const CHAIN_SHOWN = 4;

const reducedMotion = () => typeof window !== 'undefined' && window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;

/** Ask how something works; the answer is the relevant source with its call path. */
export function ExplorePage() {
  const nav = useNavigation();
  const showRaw = useModeAllows('hardcore');
  const [history, setHistory] = usePersistentState<string[]>('explore:history', []);
  const [current, setCurrent] = usePersistentState<string>('explore:current', '');
  const [draft, setDraft] = useState(current);
  const inputRef = useRef<HTMLInputElement>(null);

  const args = useMemo(() => (current ? { query: current } : null), [current]);
  const query = useQuery('ax_explore', args);
  // Only read: questions the Architecture page already loaded. Never fetched from here.
  const insightsQ = useQuery('ax_insights', INSIGHTS_ARGS, { enabled: false });
  const answer = useMemo(() => (query.result && !query.result.isError ? exploreFrom(query.result.structuredContent, query.result.text) : null), [query.result]);
  const proposed = useMemo(() => {
    const ins = insightsQ.result ? insightsFrom(insightsQ.result.structuredContent, insightsQ.result.text) : null;
    return (ins?.questions ?? []).map(plainQuestion);
  }, [insightsQ.result]);
  const suggestions = useMemo(() => suggestionsFrom(proposed, history), [proposed, history]);

  const ask = (question: string) => {
    const q = question.trim();
    if (!q) return;
    setDraft(q);
    setCurrent(q);
    setHistory((h) => rememberQuestion(h, q));
    if (nav.page === 'code-explore' && nav.item !== q) nav.setItem(q);
  };

  // A question handed over by another page (for example a suggested question on Architecture).
  useEffect(() => {
    if (nav.item && nav.item !== current) ask(nav.item);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [nav.item]);

  const submit = (event: FormEvent) => {
    event.preventDefault();
    ask(draft);
  };
  const openSymbol = (name: string) => nav.go('code-symbol', name);
  const failed = query.result?.isError ? query.result.text : query.error;

  return (
    <PageShell className="page--wide ex-page">
      <PageHero eyebrow="Code" title="Explore" subtitle="Ask how something works. The answer is the source that matters, with the path that calls it." />

      <section className="card ex-ask" aria-label="Ask a question">
        <form className={`ex-ask-form${query.loading ? ' border-run' : ''}`} role="search" onSubmit={submit}>
          <Icon name="sparkle" className="ex-ask-icon" />
          <input
            ref={inputRef}
            className="ex-ask-input"
            type="search"
            aria-label="Question or symbols"
            placeholder="How is the configuration loaded?"
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
          />
          <button type="submit" className="btn" disabled={!draft.trim() || query.loading}>
            {query.loading ? <span className="spinner" aria-hidden="true" /> : <Icon name="arrow-right" />} Ask
          </button>
        </form>
        {suggestions.length > 0 && (
          <div className="ex-suggest">
            <span className="ex-suggest-label">Try</span>
            <ul className="chip-list" aria-label="Suggested questions">
              {/* fixed-list: a few suggested questions */}
              {suggestions.map((s, i) => (
                <li key={s} style={{ animationDelay: `${i * 40}ms` }} className="ex-suggest-item">
                  <button type="button" className="chip chip--button" onClick={() => ask(s)}>{s}</button>
                </li>
              ))}
            </ul>
          </div>
        )}
      </section>

      <div className="ex-layout">
        <div className="ex-main" aria-live="polite" aria-busy={query.loading || query.refreshing}>
          {!current ? (
            <div className="card ex-idle">
              <div className="detail-placeholder">
                <Icon name="compass" />
                <span className="page-empty-title">Ask a question about the code</span>
                <span className="hint">Name a behaviour or a few symbols. The answer shows each relevant symbol, who calls it and what it calls.</span>
              </div>
            </div>
          ) : query.loading ? (
            <AnswerSkeleton question={current} />
          ) : failed ? (
            <PageCard title="No answer">
              <PageEmpty title="This question could not be answered">
                <span className="hint">{failed}</span>
                <button type="button" className="btn btn-secondary btn-sm" onClick={() => void query.refetch()}>Try again</button>
              </PageEmpty>
            </PageCard>
          ) : answer ? (
            <Answer answer={answer} question={current} refreshing={query.refreshing} onRefresh={() => void query.refetch()} onOpen={openSymbol} />
          ) : null}
          {showRaw && query.result && (
            <details className="admin-json ex-raw"><summary>Raw data</summary><JsonTree value={query.result.structuredContent ?? query.result.text} /></details>
          )}
        </div>

        <aside className="ex-side">
          {answer && answer.entries.length > 1 && (
            <PageCard title="In this answer">
              <VirtualItems items={answer.entries} what="entries">{(shown) => (<ol className="ex-outline">
                {shown.map((e) => (
                  <li key={`${e.rank}-${e.name}`}>
                    <button type="button" className="ex-outline-item" onClick={() => document.getElementById(entryAnchor(e))?.scrollIntoView({ behavior: reducedMotion() ? 'auto' : 'smooth', block: 'start' })}>
                      <Icon name={kindIcon(e.kind)} />
                      <span className="mono">{shortName(e.name)}</span>
                    </button>
                  </li>
                ))}
              </ol>)}</VirtualItems>
            </PageCard>
          )}
          <PageCard
            title="Earlier questions"
            actions={history.length > 0 ? <button type="button" className="btn btn-subtle btn-sm" onClick={() => setHistory([])}>Clear</button> : undefined}
          >
            {history.length === 0 ? <PageEmpty title="Nothing asked yet" /> : (
              <VirtualItems items={history} what="questions">{(shown) => (<ul className="ex-history" aria-label="Earlier questions">
                {shown.map((h, i) => (
                  <li key={h} className="ex-history-row" style={{ animationDelay: `${Math.min(i, 10) * 25}ms` }}>
                    <button type="button" className="ex-history-item" aria-current={h === current ? 'true' : undefined} onClick={() => ask(h)}>
                      <Icon name="history" />
                      <span>{h}</span>
                    </button>
                    <button type="button" className="icon-btn ex-history-remove" aria-label={`Forget "${h}"`} onClick={() => setHistory((all) => all.filter((x) => x !== h))}>
                      <Icon name="close" />
                    </button>
                  </li>
                ))}
              </ul>)}</VirtualItems>
            )}
          </PageCard>
        </aside>
      </div>
    </PageShell>
  );
}

const entryAnchor = (e: ExploreEntry) => `ex-entry-${e.rank}`;

function AnswerSkeleton({ question }: { question: string }) {
  return (
    <div className="ex-answer" role="status">
      <div className="card ex-summary ex-summary--loading">
        <span className="ex-summary-q">{question}</span>
        <span className="hint ex-reading"><span className="spinner" aria-hidden="true" /> Reading the graph…</span>
      </div>
      {[0, 1, 2].map((i) => (
        <div key={i} className="card ex-entry ex-entry--ghost" style={{ animationDelay: `${i * 80}ms` }}>
          <Skeleton lines={i === 0 ? 6 : 4} />
        </div>
      ))}
    </div>
  );
}

function Answer({ answer, question, refreshing, onRefresh, onOpen }: { answer: ExploreAnswer; question: string; refreshing: boolean; onRefresh: () => void; onOpen: (name: string) => void }) {
  const files = new Set(answer.entries.map((e) => e.file).filter(Boolean)).size;
  return (
    <div className="ex-answer">
      <section className="card ex-summary" aria-label="Summary">
        <div className="ex-summary-head">
          <h2 className="ex-summary-q">{answer.query || question}</h2>
          <button type="button" className="icon-btn" aria-label="Ask again" title="Ask again" onClick={onRefresh} disabled={refreshing}>
            <Icon name="refresh" className={refreshing ? 'ex-spin' : ''} />
          </button>
        </div>
        <div className="detail-badges">
          <Badge icon="symbol-method" label={`${answer.entries.length} ${answer.entries.length === 1 ? 'symbol' : 'symbols'}`} />
          {files > 0 && <Badge icon="file-code" label={`${files} ${files === 1 ? 'file' : 'files'}`} />}
          {answer.truncated && <Badge icon="warning" label="answer cut" tone="warn" />}
        </div>
        {answer.summary && <p className="ex-summary-text">{answer.summary}</p>}
        {answer.blastRadius && (
          <p className="ex-blast"><span className="ex-blast-label">Blast radius</span> {answer.blastRadius}</p>
        )}
        {answer.truncated && (
          <p className="ex-cut-note" role="note">
            <Icon name="info" /> The server kept only the first part of this answer to stay small, and the rest could not be read back. What arrived is shown below; open a symbol for its full source.
          </p>
        )}
      </section>

      {answer.prose && (
        <PageCard title="Answer" className="ex-prose">
          <div className="card-body"><Markdown text={answer.prose} /></div>
        </PageCard>
      )}

      {answer.entries.length === 0 && !answer.prose ? (
        <PageCard><PageEmpty title="No matching symbols"><span className="hint">Try other words, or name a function or type.</span></PageEmpty></PageCard>
      ) : (
        answer.entries.map((entry, i) => <EntryCard key={`${entry.rank}-${entry.name}`} entry={entry} index={i} onOpen={onOpen} />)
      )}
    </div>
  );
}

function Score({ score }: { score: number | null }) {
  if (score === null) return null;
  const pct = Math.round(Math.max(0, Math.min(1, score)) * 100);
  return (
    <span className="ex-score" title={`Relevance ${score.toFixed(3)}`}>
      <span className="ex-score-track"><span style={{ width: `${pct}%` }} /></span>
      <span className="ex-score-num num">{score.toFixed(2)}</span>
    </span>
  );
}

function EntryCard({ entry, index, onOpen }: { entry: ExploreEntry; index: number; onOpen: (name: string) => void }) {
  const short = shortName(entry.name);
  const where = `${entry.file}${entry.startLine !== null ? `:${entry.startLine}` : ''}${entry.endLine !== null && entry.endLine !== entry.startLine ? `-${entry.endLine}` : ''}`;
  return (
    <article id={entryAnchor(entry)} className="card ex-entry" style={{ animationDelay: `${Math.min(index, 8) * 70}ms` }} aria-label={entry.name}>
      <header className="ex-entry-head">
        <span className="ex-rank num" aria-hidden="true">{String(entry.rank).padStart(2, '0')}</span>
        <div className="ex-entry-title">
          <button type="button" className="ex-symbol mono" onClick={() => onOpen(entry.name)} title="Open on the Symbol page">
            {short} <Icon name="link-external" className="ex-symbol-go" />
          </button>
          {short !== entry.name && <span className="ex-qualified mono">{entry.name}</span>}
        </div>
        <Score score={entry.score} />
      </header>
      <div className="ex-meta">
        {entry.kind && <Badge icon={kindIcon(entry.kind)} label={entry.kind.toLowerCase()} />}
        {entry.file && <span className="ex-where mono" title={where}><Icon name="file-code" /> {where}</span>}
        {entry.partial && <Badge icon="warning" label="cut off" tone="warn" />}
      </div>
      {entry.signature && <code className="ex-signature mono">{entry.signature}</code>}
      <CallChain entry={entry} onOpen={onOpen} />
      <SourceView entry={entry} onOpen={onOpen} />
    </article>
  );
}

function NeighborChip({ n, onOpen, side }: { n: Neighbor; onOpen: (name: string) => void; side: 'in' | 'out' }) {
  const tag = [n.edge, n.confidence].filter(Boolean).join(' · ');
  return (
    <li className={`ex-chain-item ex-chain-item--${side}`}>
      <button type="button" className="ex-chain-chip" onClick={() => onOpen(n.name)} title={`${n.name}${n.file ? ` — ${n.file}${n.line !== null ? `:${n.line}` : ''}` : ''}${tag ? ` [${tag}]` : ''}`}>
        <Icon name={kindIcon(n.kind)} />
        <span className="mono">{shortName(n.name)}</span>
        {n.edge ? <span className="ex-chain-tag">{n.edge}</span> : <span className="ex-chain-tag ex-chain-tag--far">indirect</span>}
      </button>
    </li>
  );
}

/** Callers → symbol → callees, as a chain you can follow. */
function CallChain({ entry, onOpen }: { entry: ExploreEntry; onOpen: (name: string) => void }) {
  const [all, setAll] = useState(false);
  if (entry.callersTotal === 0 && entry.calleesTotal === 0 && entry.callers.length === 0 && entry.callees.length === 0) {
    return <p className="hint ex-chain-none"><Icon name="debug-disconnect" /> No callers or callees in the graph.</p>;
  }
  const callers = all ? entry.callers : entry.callers.slice(0, CHAIN_SHOWN);
  const callees = all ? entry.callees : entry.callees.slice(0, CHAIN_SHOWN);
  const moreIn = Math.max(entry.callersTotal, entry.callers.length) - callers.length;
  const moreOut = Math.max(entry.calleesTotal, entry.callees.length) - callees.length;
  const canExpand = entry.callers.length > callers.length || entry.callees.length > callees.length;
  return (
    <div className="ex-chain" aria-label="Call path">
      <div className="ex-chain-col">
        <span className="ex-chain-label">Called by <span className="num">{Math.max(entry.callersTotal, entry.callers.length)}</span></span>
        {callers.length === 0 ? <span className="hint ex-chain-empty">nothing</span> : (
          <ul className="ex-chain-list">{callers.map((n) => <NeighborChip key={`${n.name}@${n.file}:${n.line ?? ''}`} n={n} onOpen={onOpen} side="in" />)}</ul>
        )}
        {moreIn > 0 && <span className="hint ex-chain-more">+{moreIn} more</span>}
      </div>
      <span className="ex-chain-arrow" aria-hidden="true" />
      <div className="ex-chain-focus">
        <Icon name={kindIcon(entry.kind)} />
        <span className="mono">{shortName(entry.name)}</span>
      </div>
      <span className="ex-chain-arrow" aria-hidden="true" />
      <div className="ex-chain-col">
        <span className="ex-chain-label">Calls <span className="num">{Math.max(entry.calleesTotal, entry.callees.length)}</span></span>
        {callees.length === 0 ? <span className="hint ex-chain-empty">nothing</span> : (
          <ul className="ex-chain-list">{callees.map((n) => <NeighborChip key={`${n.name}@${n.file}:${n.line ?? ''}`} n={n} onOpen={onOpen} side="out" />)}</ul>
        )}
        {moreOut > 0 && <span className="hint ex-chain-more">+{moreOut} more</span>}
      </div>
      {(canExpand || all) && (
        <button type="button" className="btn btn-subtle btn-sm ex-chain-toggle" onClick={() => setAll((v) => !v)}>{all ? 'Show fewer' : 'Show all'}</button>
      )}
    </div>
  );
}

function SourceView({ entry, onOpen }: { entry: ExploreEntry; onOpen: (name: string) => void }) {
  const [open, setOpen] = useState(false);
  const language = languageFromPath(entry.file);
  // Plain until the grammar has loaded; highlightLine escapes the text either way.
  const ready = useLanguageReady(language);
  if (entry.source.length === 0) {
    return entry.sourceNote ? <p className="hint ex-source-note"><Icon name="info" /> {entry.sourceNote}</p> : null;
  }
  const lines = open ? entry.source : entry.source.slice(0, SOURCE_PREVIEW);
  const hidden = entry.source.length - lines.length;
  const width = String(entry.source.reduce((m, l) => Math.max(m, l.n ?? 0), 0)).length;
  return (
    <div className="ex-source-wrap">
      {entry.sourceNote && <p className="hint ex-source-note"><Icon name="info" /> {entry.sourceNote}</p>}
      <div className="code-block">
      <div className="ex-source" role="region" aria-label={`Source of ${entry.name}`} tabIndex={0} style={{ ['--ln-width' as string]: `${width + 1}ch` }}>
        <pre className="hl"><code>
          {lines.map((l, i) => (
            <span key={i} className="ex-line"><span className="ex-ln" aria-hidden={l.n === null}>{l.n ?? ''}</span><span className="ex-code" dangerouslySetInnerHTML={{ __html: highlightLine(l.text, ready ? language : '') }} />{'\n'}</span>
          ))}
        </code></pre>
      </div>
      <CopyCode text={lines.map((l) => l.text).join('\n')} />
      </div>
      <div className="ex-source-foot">
        {hidden > 0 && <button type="button" className="btn btn-subtle btn-sm" onClick={() => setOpen(true)}><Icon name="unfold" /> Show {hidden} more {hidden === 1 ? 'line' : 'lines'}</button>}
        {open && entry.source.length > SOURCE_PREVIEW && <button type="button" className="btn btn-subtle btn-sm" onClick={() => setOpen(false)}><Icon name="fold" /> Show less</button>}
        {(entry.sourceCut || entry.partial) && (
          <span className="ex-source-cut">
            <Icon name="warning" /> {entry.partial ? 'The answer stops here.' : 'The server shortened this body.'}
            <button type="button" className="btn btn-subtle btn-sm" onClick={() => onOpen(entry.name)}>Open the full symbol</button>
          </span>
        )}
      </div>
    </div>
  );
}
