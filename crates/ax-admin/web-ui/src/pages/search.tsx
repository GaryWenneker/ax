import { useEffect, useMemo, useRef, useState, type FormEvent, type KeyboardEvent } from 'react';
import Badge from '../components/Badge';
import {
  NO_HIT_FILTER, answerSymbols, baseName, citedNumbers, codeEvidence, coverageLine, finishedLines, facetsOf, filterHits, groupHits, isCodeKind, kindIcon, kindLabel, looksNatural, matchParts, mergeHits, modelShortName, pushRecent, searchFrom, toggled,
  type Facet, type GroupBy, type HitFilter, type MeaningAnswer, type SymbolHit,
} from '../searchModel';
import { useMeaningSearch, useSearchModels, useTermHits, type SearchModels } from '../searchAssist';
import AnswerChat, { AnswerText } from '../components/chat/AnswerChat';
import AskAxAnswer from '../components/AskAxAnswer';
import { classify, isHistoryQuestion } from '../askAx';
import type { ContextTurn } from '../components/chat/chatModel';
import { checkAnswer } from '../groundedAnswer';
import { languageOf } from '../historyAnswer';
import { isQuestion } from '../historyModel';
import { useNavigation, usePersistentState, useQuery } from '../store/hooks';
import { Segmented } from '../ui/Controls';
import CountUp from '../ui/CountUp';
import Icon from '../ui/Icon';
import { PageCard, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';
import '../styles/pages/code.css';
import Code from '../components/Code';
import { VirtualItems } from '../ui/VirtualList';

const DEBOUNCE_MS = 320;
const NO_HITS: SymbolHit[] = [];
const MIN_CHARS = 2;
const GROUPS: readonly GroupBy[] = ['none', 'kind', 'file'];

/** The name with the part that matches the query marked. */
export function Marked({ text, query }: { text: string; query: string }) {
  return <>{matchParts(text, query).map((part, i) => (part.match ? <mark key={i} className="code-mark">{part.text}</mark> : <span key={i}>{part.text}</span>))}</>;
}

/** A small tile with the icon of a symbol kind. */
export function KindTile({ kind, size = 'md' }: { kind: string; size?: 'md' | 'lg' }) {
  return (
    <span className={`code-kind code-kind--${size}`} data-kind={kind} aria-hidden="true">
      <Icon name={kindIcon(kind)} />
    </span>
  );
}

/** Find any symbol in the index; choosing one opens it on the Symbol page. */
export function SearchPage() {
  const nav = useNavigation();
  const [draft, setDraft] = usePersistentState('search:draft', '');
  const [term, setTerm] = useState(() => draft.trim());
  const [recent, setRecent] = usePersistentState<string[]>('search:recent', []);
  const [filter, setFilter] = usePersistentState<HitFilter>('search:filter', NO_HIT_FILTER);
  const [group, setGroup] = usePersistentState<GroupBy>('search:group', 'none');
  const [at, setAt] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLUListElement>(null);

  // Search as you type, once the words settle.
  useEffect(() => {
    const next = draft.trim();
    if (next === term) return undefined;
    if (next.length > 0 && next.length < MIN_CHARS) return undefined;
    const timer = window.setTimeout(() => setTerm(next), next ? DEBOUNCE_MS : 0);
    return () => window.clearTimeout(timer);
  }, [draft, term]);

  // "/" jumps to the search field, as in most code tools.
  useEffect(() => {
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (event.key !== '/' || event.metaKey || event.ctrlKey || event.altKey) return;
      const target = event.target as HTMLElement | null;
      if (target && (target.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName))) return;
      const field = input.current;
      if (!field || field.offsetParent === null) return; // This page is not the one on screen.
      event.preventDefault();
      field.focus();
      field.select();
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, []);

  const query = useQuery('ax_search', term ? { query: term } : null, { maxAgeMs: 60_000 });
  const answer = useMemo(() => (query.result ? searchFrom(query.result.structuredContent, query.result.text) : null), [query.result]);
  const wordHits = useMemo(() => answer?.hits ?? [], [answer]);
  // Active models add to the name search; without them nothing below changes the hits.
  const models = useSearchModels();
  const natural = looksNatural(term);
  const meaning = useMeaningSearch(term, models.meaning !== null);
  const termHits = useTermHits(term, models.answer !== null && natural);
  const meaningHits = meaning.answer?.available ? meaning.answer.hits : NO_HITS;
  const hits = useMemo(() => mergeHits(wordHits, meaningHits, term, termHits.hits), [wordHits, meaningHits, term, termHits.hits]);
  const bestByName = wordHits[0]?.score ?? null;
  // While symbols are still being embedded the hits keep changing: the answer waits for them.
  const indexing = meaning.answer?.indexing === true;
  const settled = !query.loading && !meaning.loading && !termHits.busy && !indexing;
  // The answer is a chat with ax's model over the top hits: a follow-up gets the same symbols as
  // evidence, and every answer is checked against them (rule model-answers-grounded).
  const asking = models.answer !== null && natural;
  const sources = useMemo(() => hits.slice(0, 6), [hits]);
  const symbols = useMemo(() => answerSymbols(sources), [sources]);
  const requestFor = (question: string, conversation: ContextTurn[]) => ({ action: 'code', question, symbols, earlierTurns: conversation });
  // A question that is not about code (history, rules, calls, status, specs, notes) goes to Ask ax's router.
  const ownAnswer = (question: string, first: boolean) => {
    const intents = first ? [] : classify(question);
    return intents.length > 0 && !intents.includes('code') ? { text: question, reaction: '🧭', view: 'ask' } : null;
  };
  const ground = (text: string, done: boolean) => {
    const evidence = codeEvidence(symbols);
    const lang = languageOf(term);
    const lines = finishedLines(text, done);
    const checked = lines.trim() ? checkAnswer(lines, evidence, term, lang) : null;
    return checked && (!checked.empty || done) ? checked.text : done ? checkAnswer('', evidence, term, lang).text : '';
  };
  const facets = useMemo(() => facetsOf(hits), [hits]);
  // A remembered filter only counts for values these results have.
  const effective = useMemo<HitFilter>(() => ({
    kinds: filter.kinds.filter((k) => facets.kinds.some((f) => f.value === k)),
    languages: filter.languages.filter((l) => facets.languages.some((f) => f.value === l)),
  }), [filter, facets]);
  const shown = useMemo(() => filterHits(hits, effective), [hits, effective]);
  const groups = useMemo(() => groupHits(shown, group), [shown, group]);
  const ordered = useMemo(() => groups.flatMap((g) => g.hits), [groups]);
  const current = ordered[Math.min(at, ordered.length - 1)] ?? null;
  const filtered = effective.kinds.length + effective.languages.length > 0;

  useEffect(() => setAt(0), [term, effective, group]);

  const remember = (q: string) => setRecent((list) => pushRecent(list, q));
  const run = (q: string) => {
    const next = q.trim();
    setDraft(q);
    if (!next) { setTerm(''); return; }
    remember(next);
    if (next === term) void query.refetch();
    else setTerm(next);
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    run(draft);
  };
  const open = (hit: SymbolHit) => {
    if (term) remember(term);
    nav.go('code-symbol', hit.qualifiedName);
  };

  const focusRow = (index: number) => {
    const next = Math.max(0, Math.min(ordered.length - 1, index));
    setAt(next);
    list.current?.querySelector<HTMLElement>(`[data-index="${next}"]`)?.focus();
  };
  const onRowKey = (event: KeyboardEvent<HTMLLIElement>, index: number, hit: SymbolHit) => {
    switch (event.key) {
      case 'ArrowDown': focusRow(index + 1); break;
      case 'ArrowUp': if (index === 0) input.current?.focus(); else focusRow(index - 1); break;
      case 'Home': focusRow(0); break;
      case 'End': focusRow(ordered.length - 1); break;
      case 'Enter': case ' ': open(hit); break;
      case 'Escape': input.current?.focus(); break;
      default: return;
    }
    event.preventDefault();
  };

  const searching = query.loading || (draft.trim().length >= MIN_CHARS && draft.trim() !== term);
  const failed = query.result?.isError === true || (query.error !== null && !query.result);
  const noMatchText = answer && hits.length === 0 && !answer.structured && query.result && !/\(no matches\)/.test(query.result.text) && !/^\[ax (cache hit|context cache)\]/.test(query.result.text.trimStart()) ? query.result.text.trim() : '';
  // A question in plain words is about history, not a symbol name.
  const asksHistory = isQuestion(term);
  // "Welke bestanden zijn als laatste aangepast?": ax answers it from history itself; symbols
  // whose names share a word are no answer to it, so they are not shown as one.
  const historyFirst = useMemo(() => isHistoryQuestion(term), [term]);
  const toHistory = () => nav.go('memory-history', term);

  return (
    <PageShell className="page--wide page--fill code-page">
      <PageHero eyebrow="Code Intelligence" title="Search" subtitle="Find any function, type or file in the index. Choose a result to open its source, callers and impact." />

      <form className="code-search" role="search" aria-label="Symbols" onSubmit={submit}>
        <span className="code-search-icon">{searching ? <span className="spinner" aria-hidden="true" /> : <Icon name="search" />}</span>
        <input
          ref={input}
          type="search"
          className="code-search-input"
          aria-label="Symbol search"
          placeholder="Search symbols, for example parse_config"
          autoComplete="off"
          spellCheck={false}
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'ArrowDown' && ordered.length > 0) { e.preventDefault(); focusRow(at); }
            else if (e.key === 'Escape' && draft) { e.preventDefault(); setDraft(''); }
          }}
        />
        <kbd className="code-search-kbd" aria-hidden="true">/</kbd>
        <button type="submit" className="btn" disabled={!draft.trim()}>Run</button>
      </form>

      {recent.length > 0 && (
        <div className="code-recent" aria-label="Recent searches" role="group">
          <span className="code-recent-label"><Icon name="history" /> Recent</span>
          <ul className="chip-list">
            {/* fixed-list: the last few searches of this browser */}
            {recent.map((q) => (
              <li key={q}><button type="button" className="chip chip--button mono" onClick={() => run(q)} aria-pressed={q === term}>{q}</button></li>
            ))}
          </ul>
          <button type="button" className="btn btn-subtle btn-sm" onClick={() => setRecent([])}>Clear</button>
        </div>
      )}

      {term && answer && !failed && (
        <div className="stat-strip" aria-label="Results in numbers">
          <span className="stat"><span className="stat-value num"><CountUp value={hits.length} /></span><span className="stat-label">results</span></span>
          <span className="stat"><span className="stat-value num">{facets.kinds.length}</span><span className="stat-label">kinds</span></span>
          <span className="stat"><span className="stat-value num">{facets.languages.length}</span><span className="stat-label">languages</span></span>
          <span className="stat"><span className="stat-value num">{facets.files}</span><span className="stat-label">files</span></span>
          {query.refreshing && <span className="stat-refresh"><span className="spinner" /> refreshing</span>}
        </div>
      )}

      {term && (models.meaning || models.answer) && (
        <ModelsUsed models={models} meaning={meaning.answer} natural={natural} terms={termHits.terms} busy={meaning.loading || termHits.busy} onTerm={run} />
      )}

      {term && historyFirst && (
        <PageCard className="code-history-answer" title="Answer from history" description="This asks what happened, not where code is: ax answers it from chats, commits and changed files.">
          <div className="card-body" data-testid="search-history-answer">
            <AskAxAnswer question={term} />
            <button type="button" className="btn btn-subtle btn-sm" onClick={toHistory}><Icon name="history" /> Open in History</button>
          </div>
        </PageCard>
      )}

      {term && asking && settled && hits.length > 0 && !historyFirst && (
        <AnswerChat
          chatKey="search"
          seed={term}
          ready
          title="Answer"
          about="over the top results"
          scope={[`Top ${sources.length} results`]}
          placeholder="Ask a follow-up about this code…"
          requestFor={requestFor}
          ownAnswer={ownAnswer}
          ground={ground}
          renderAnswer={(m, _first, shown) => m.view === 'ask' ? <AskAxAnswer question={m.text} /> : (
            <div data-testid="search-answer">
              <AnswerText message={m} shown={shown} />
              {shown && m.state !== 'streaming' && <AnswerSources text={shown} sources={sources} onOpen={open} />}
            </div>
          )}
        />
      )}

      {term && asksHistory && !historyFirst && hits.length > 0 && (
        <div className="callout callout--info code-history-hint" role="note">
          <Icon name="history" /> <span>Asking what was done? History searches all chats, commits and memories.</span>
          <button type="button" className="btn btn-subtle btn-sm" onClick={toHistory}>Search in History</button>
        </div>
      )}

      {!term ? (
        <Idle recent={recent} onPick={run} />
      ) : historyFirst ? null : (
        <div className="master-detail code-results-layout">
          <PageCard
            className="master"
            title={filtered ? `${shown.length} of ${hits.length} results` : 'Results'}
            description={`For “${term}”, best match first.`}
            actions={<Segmented label="Group" value={group} options={GROUPS} onChange={setGroup} render={(v) => (v === 'none' ? 'Ranked' : v === 'kind' ? 'By kind' : 'By file')} />}
          >
            <div className="log-body code-results" aria-busy={query.loading || query.refreshing}>
              {query.loading || (meaning.loading && hits.length === 0) ? (
                <ResultSkeleton />
              ) : failed ? (
                <div data-testid="tool-result" data-outcome="error">
                  <PageEmpty title="The search failed">
                    <span className="hint">{query.result?.text || query.error}</span>
                    <button type="button" className="btn btn-secondary btn-sm" onClick={() => void query.refetch()}>Try again</button>
                  </PageEmpty>
                </div>
              ) : (
                <div data-testid="tool-result" data-outcome="ok" className="code-results-body">
                  {hits.length === 0 ? (
                    <PageEmpty title={asksHistory ? 'This reads as a question' : `Nothing found for “${term}”`}>
                      {asksHistory ? (
                        <>
                          <span className="hint">Search finds names in the code. Questions about what was done, and when, are answered by History, which searches all chats, commits and memories.</span>
                          <button type="button" className="btn btn-sm" data-testid="search-in-history" onClick={toHistory}><Icon name="history" /> Search in History</button>
                        </>
                      ) : noMatchText ? <Code className="code-fallback" language="markdown" text={noMatchText} /> : <span className="hint">Try a shorter name, or part of it.</span>}
                    </PageEmpty>
                  ) : shown.length === 0 ? (
                    <PageEmpty title="No results with these filters">
                      <button type="button" className="btn btn-subtle btn-sm" onClick={() => setFilter(NO_HIT_FILTER)}>Clear filters</button>
                    </PageEmpty>
                  ) : (
                    <ul ref={list} className="policy-list code-hit-list" role="listbox" aria-label="Search results" key={`${term}|${group}`}>
                      {groups.map((g) => {
                        const offset = ordered.indexOf(g.hits[0] as SymbolHit);
                        return [
                          g.label ? (
                            <li key={`group-${g.key}`} role="presentation" className="code-group-head">
                              {group === 'kind' ? <KindTile kind={g.key} /> : <Icon name="file-code" />}
                              <span className="mono">{g.label}</span>
                              <span className="code-group-count num">{g.hits.length}</span>
                            </li>
                          ) : null,
                          ...g.hits.map((hit, i) => {
                            const index = offset + i;
                            return (
                              <li
                                key={hit.id}
                                data-index={index}
                                role="option"
                                aria-selected={index === at}
                                tabIndex={index === at ? 0 : -1}
                                className="policy-row code-hit"
                                style={{ animationDelay: `${Math.min(index, 16) * 18}ms` }}
                                onClick={() => open(hit)}
                                onMouseEnter={() => setAt(index)}
                                onFocus={() => setAt(index)}
                                onKeyDown={(e) => onRowKey(e, index, hit)}
                              >
                                <KindTile kind={hit.kind} />
                                <span className="code-hit-main">
                                  <span className="code-hit-name mono"><Marked text={hit.name} query={term} /></span>
                                  <span className="code-hit-loc mono" title={hit.file}>{hit.file}:{hit.startLine}</span>
                                  {hit.snippet && <span className="code-hit-snippet mono">{hit.snippet}</span>}
                                </span>
                                <span className="code-hit-badges">
                                  {(hit.found === 'meaning' || hit.found === 'both') && <span className="code-hit-how" data-testid="by-meaning" title={hit.found === 'both' ? 'Found by name and by meaning' : 'Found by meaning'}><Icon name="sparkle" /> by meaning</span>}
                                  {hit.found === 'term' && <span className="code-hit-how code-hit-how--term" title="Found by a search term the answer model suggested"><Icon name="lightbulb" /> via terms</span>}
                                  <Badge icon={kindIcon(hit.kind)} label={kindLabel(hit.kind)} />
                                  {hit.language !== 'unknown' && <Badge icon="code" label={hit.language} />}
                                </span>
                                <Icon name="chevron-right" className="code-hit-go" />
                              </li>
                            );
                          }),
                        ];
                      })}
                    </ul>
                  )}
                </div>
              )}
            </div>
          </PageCard>

          <div className="detail">
            {current && <Preview key={current.id} hit={current} best={bestByName} onOpen={() => open(current)} />}
            {hits.length > 0 && (
              <PageCard title="Refine" description="Show only some kinds or languages.">
                <div className="card-body code-facets">
                  <FacetGroup label="Kind" facets={facets.kinds} chosen={effective.kinds} icon={kindIcon} render={kindLabel} onToggle={(v) => setFilter({ ...filter, kinds: toggled(effective.kinds, v) })} />
                  {facets.languages.length > 0 && (
                    <FacetGroup label="Language" facets={facets.languages} chosen={effective.languages} icon={() => 'code'} render={(v) => v} onToggle={(v) => setFilter({ ...filter, languages: toggled(effective.languages, v) })} />
                  )}
                  {filtered && <button type="button" className="btn btn-subtle btn-sm" onClick={() => setFilter(NO_HIT_FILTER)}><Icon name="clear-all" /> Clear filters</button>}
                </div>
              </PageCard>
            )}
          </div>
        </div>
      )}
    </PageShell>
  );
}

function ResultSkeleton() {
  return (
    <div className="code-skeleton" aria-hidden="true">
      {Array.from({ length: 7 }, (_, i) => (
        <span key={i} className="code-skeleton-row" style={{ animationDelay: `${i * 60}ms` }}>
          <span className="skeleton code-skeleton-tile" />
          <span className="code-skeleton-lines">
            <span className="skeleton" style={{ width: `${62 - (i % 3) * 12}%`, height: 11 }} />
            <span className="skeleton" style={{ width: `${40 + (i % 2) * 16}%`, height: 9 }} />
          </span>
        </span>
      ))}
    </div>
  );
}

function FacetGroup({ label, facets, chosen, icon, render, onToggle }: {
  label: string;
  facets: readonly Facet[];
  chosen: readonly string[];
  icon: (value: string) => string;
  render: (value: string) => string;
  onToggle: (value: string) => void;
}) {
  const max = Math.max(1, ...facets.map((f) => f.count));
  return (
    <div className="code-facet" role="group" aria-label={label}>
      <span className="code-facet-label">{label}</span>
      <VirtualItems items={facets} what="values">{(shown) => (<ul className="code-facet-list">
        {shown.map((f, i) => {
          const on = chosen.includes(f.value);
          return (
            <li key={f.value} style={{ animationDelay: `${i * 30}ms` }}>
              <button type="button" className={`code-facet-item${on ? ' code-facet-item--on' : ''}`} aria-pressed={on} onClick={() => onToggle(f.value)}>
                <Icon name={icon(f.value)} />
                <span className="code-facet-name">{render(f.value)}</span>
                <span className="code-facet-track"><span style={{ width: `${Math.round((f.count / max) * 100)}%` }} /></span>
                <span className="code-facet-count num">{f.count}</span>
              </button>
            </li>
          );
        })}
      </ul>)}</VirtualItems>
    </div>
  );
}

function Preview({ hit, best, onOpen }: { hit: SymbolHit; best: number | null; onOpen: () => void }) {
  const folders = hit.file.split(/[\\/]/).slice(0, -1);
  const lines = hit.endLine >= hit.startLine && hit.startLine > 0 ? hit.endLine - hit.startLine + 1 : null;
  const byMeaning = hit.found === 'meaning';
  // A cosine (by meaning) and a name score are not on one scale: each shows its own.
  const relevance = hit.score === null ? null : byMeaning ? Math.max(4, Math.round(hit.score * 100)) : best ? Math.max(4, Math.round((hit.score / best) * 100)) : null;
  return (
    <PageCard className="detail-card code-preview">
      <div className="detail-head">
        <div className="code-preview-title">
          <KindTile kind={hit.kind} size="lg" />
          <div className="code-preview-name">
            <h2 className="detail-title mono">{hit.name}</h2>
            <span className="code-qualified mono" title={hit.qualifiedName}>{hit.qualifiedName}</span>
          </div>
        </div>
        <div className="detail-badges">
          <Badge icon={kindIcon(hit.kind)} label={kindLabel(hit.kind)} />
          {hit.language !== 'unknown' && <Badge icon="code" label={hit.language} />}
          {lines !== null && <Badge icon="list-ordered" label={`${lines} ${lines === 1 ? 'line' : 'lines'}`} />}
        </div>
        <dl className="detail-meta">
          <dt>Folder</dt>
          <dd className="code-folders mono">{folders.length ? folders.map((f, i) => <span key={i}>{f}</span>) : <span>/</span>}</dd>
          <dt>File</dt>
          <dd className="mono">{baseName(hit.file)}:{hit.startLine}{hit.endLine > hit.startLine ? `–${hit.endLine}` : ''}</dd>
          {relevance !== null && (
            <>
              <dt>{byMeaning ? 'Meaning' : 'Match'}</dt>
              <dd className="code-relevance"><span className="code-relevance-track"><span style={{ width: `${relevance}%` }} /></span><span className="num hint">{hit.score?.toFixed(2)}</span></dd>
            </>
          )}
        </dl>
        {hit.snippet && <Code className="code-snippet mono" text={hit.snippet} language={hit.language} />}
        <div className="detail-actions">
          {isCodeKind(hit.kind) ? (
            <button type="button" className="btn btn-sm" onClick={onOpen}><Icon name="go-to-file" /> Open symbol</button>
          ) : (
            <button type="button" className="btn btn-secondary btn-sm" onClick={onOpen}><Icon name="go-to-file" /> Open</button>
          )}
          <span className="hint"><kbd>↵</kbd> opens · <kbd>↑</kbd> <kbd>↓</kbd> move</span>
        </div>
      </div>
    </PageCard>
  );
}

/** Which models this search used: names always, meaning and terms when their model is on. */
function ModelsUsed({ models, meaning, natural, terms, busy, onTerm }: {
  models: SearchModels;
  meaning: MeaningAnswer | null;
  natural: boolean;
  terms: readonly string[];
  busy: boolean;
  onTerm: (term: string) => void;
}) {
  const coverage = meaning ? coverageLine(meaning) : '';
  return (
    <div className="code-models" role="note" aria-label="Models used" data-testid="search-models">
      <span className="code-models-label">Searched</span>
      <span className="code-model-chip"><Icon name="symbol-key" /> by name</span>
      {models.meaning && (
        <span className="code-model-chip code-model-chip--on" title={meaning?.reason ?? undefined} data-testid="search-model-meaning">
          <Icon name="sparkle" /> by meaning · {modelShortName(models.meaning.name)}
          {coverage && <span className="code-model-note">{coverage}{meaning?.indexing ? ', indexing…' : ''}</span>}
        </span>
      )}
      {models.answer && (
        <span className={`code-model-chip${natural ? ' code-model-chip--on' : ''}`} data-testid="search-model-answer" title={natural ? 'Search terms and a short answer' : 'Used for questions in plain words'}>
          <Icon name="lightbulb" /> terms and answer · {modelShortName(models.answer.name)}
        </span>
      )}
      {busy && <span className="spinner" aria-label="Searching" />}
      {terms.length > 0 && (
        <span className="code-model-terms">
          <span className="hint">Also searched</span>
          {terms.map((t) => <button key={t} type="button" className="chip chip--button mono" onClick={() => onTerm(t)}>{t}</button>)}
        </span>
      )}
    </div>
  );
}

/** The symbols the answer cites, as links; the ones it did not cite stay listed below them. */
function AnswerSources({ text, sources, onOpen }: { text: string; sources: readonly SymbolHit[]; onOpen: (hit: SymbolHit) => void }) {
  if (sources.length === 0) return null;
  const cited = citedNumbers(text).filter((n) => n <= sources.length);
  const order = [...cited, ...sources.map((_, i) => i + 1).filter((n) => !cited.includes(n))];
  return (
    <ol className="code-answer-sources" aria-label="Sources">
      {/* fixed-list: at most six symbols the answer read */}
      {order.map((n) => {
        const hit = sources[n - 1]!;
        return (
          <li key={hit.id} className={cited.includes(n) ? 'code-answer-source--cited' : undefined}>
            <button type="button" className="code-answer-source" onClick={() => onOpen(hit)}>
              <span className="code-answer-n num">[{n}]</span>
              <KindTile kind={hit.kind} />
              <span className="mono">{hit.name}</span>
              <span className="hint mono">{baseName(hit.file)}:{hit.startLine}</span>
            </button>
          </li>
        );
      })}
    </ol>
  );
}

function Idle({ recent, onPick }: { recent: readonly string[]; onPick: (q: string) => void }) {
  return (
    <PageCard className="code-idle">
      <div className="detail-placeholder">
        <Icon name="search" />
        <p>Type at least {MIN_CHARS} characters. Results come in as you type.</p>
        <p className="hint"><kbd>/</kbd> focus search · <kbd>↓</kbd> into the results · <kbd>↵</kbd> open</p>
        {recent.length === 0 && (
          <div className="code-idle-try">
            <span className="hint">Try</span>
            {['main', 'config', 'handler'].map((q) => <button key={q} type="button" className="chip chip--button mono" onClick={() => onPick(q)}>{q}</button>)}
          </div>
        )}
      </div>
    </PageCard>
  );
}
