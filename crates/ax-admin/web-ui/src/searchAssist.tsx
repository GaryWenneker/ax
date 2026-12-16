// The active models on the Search page: search by meaning (an embedding model ranks
// symbols), search terms and a short written answer (the answer model). Every hook here
// does nothing when its model is off, so without models the page is the plain name search.

import { useEffect, useMemo, useRef, useState } from 'react';
import { useActiveConnection } from './activeConnection';
import { callTool } from './api';
import { parsePoll, parseStart } from './answerModel';
import { checkAnswer } from './groundedAnswer';
import { languageOf } from './historyAnswer';
import { ANSWER_TOOL, answerStatus, type ModelReply } from './components/ModelAnswer';
import { parseStatus } from './semanticModel';
import { answerSymbols, codeEvidence, finishedLines, meaningFrom, searchFrom, termsFrom, type MeaningAnswer, type SymbolHit } from './searchModel';
import { useQuery } from './store/hooks';

const POLL_MS = 150;

export interface SearchModels {
  /** The search-by-meaning model, when one is on. */
  meaning: { id: string | null; name: string | null } | null;
  /** The answer model, when one is on. */
  answer: { id: string | null; name: string | null } | null;
}

/** Which models are on, asked once a minute; anything unclear reads as "off". */
export function useSearchModels(): SearchModels {
  const { id: connectionId } = useActiveConnection();
  const status = useQuery('ax_neural_model', { action: 'status' }, { maxAgeMs: 60_000 });
  const parsed = status.result && !status.result.isError ? parseStatus(status.result.structuredContent) : null;
  const [answer, setAnswer] = useState<SearchModels['answer']>(null);
  useEffect(() => {
    let live = true;
    void answerStatus(connectionId).then((s) => { if (live) setAnswer(s?.available ? { id: s.model, name: s.modelName } : null); });
    return () => { live = false; };
  }, [connectionId]);
  return useMemo(() => ({
    meaning: parsed?.state === 'on' && parsed.embedderBuilt ? { id: parsed.model, name: parsed.modelName } : null,
    answer,
  }), [parsed?.state, parsed?.embedderBuilt, parsed?.model, parsed?.modelName, answer]); // eslint-disable-line react-hooks/exhaustive-deps
}

/**
 * `ax_search {semantic: true}` for `term`, when a search-by-meaning model is on. While the
 * symbols are still being embedded, it asks again every few seconds so new hits come in.
 */
export function useMeaningSearch(term: string, on: boolean): { answer: MeaningAnswer | null; loading: boolean } {
  const query = useQuery('ax_search', on && term ? { query: term, semantic: true } : null, { maxAgeMs: 60_000 });
  const answer = useMemo(() => (query.result && !query.result.isError ? meaningFrom(query.result.structuredContent, query.result.text) : null), [query.result]);
  const indexing = answer?.indexing === true;
  const refetch = query.refetch;
  useEffect(() => {
    if (!indexing) return undefined;
    const timer = window.setTimeout(() => void refetch(), 4_000);
    return () => window.clearTimeout(timer);
  }, [indexing, refetch, answer?.indexed]);
  return { answer, loading: on && !!term && query.loading };
}

/** Runs an `ax_answer` job to the end and hands each poll to `onPoll`. Returns a stop function. */
function runJob(connectionId: string, start: Record<string, unknown>, onPoll: (raw: unknown, done: boolean) => void, onFail: () => void): () => void {
  let live = true;
  let job: string | null = null;
  let finished = false;
  let timer: number | null = null;
  const poll = async () => {
    if (!live || !job) return;
    try {
      const result = await callTool(connectionId, ANSWER_TOOL, { action: 'poll', job });
      const p = result.isError ? null : parsePoll(result.structuredContent);
      if (!live) return;
      if (!p || (p.error && !p.text)) { finished = true; onFail(); return; }
      onPoll(result.structuredContent, p.done);
      if (p.done) { finished = true; return; }
      timer = window.setTimeout(() => void poll(), POLL_MS);
    } catch {
      finished = true;
      if (live) onFail();
    }
  };
  void (async () => {
    try {
      const result = await callTool(connectionId, ANSWER_TOOL, start);
      job = result.isError ? null : parseStart(result.structuredContent);
    } catch {
      job = null;
    }
    if (!live) {
      if (job) void callTool(connectionId, ANSWER_TOOL, { action: 'cancel', job }).catch(() => {});
      return;
    }
    if (!job) { finished = true; onFail(); return; }
    void poll();
  })();
  return () => {
    live = false;
    if (timer !== null) window.clearTimeout(timer);
    if (job && !finished) void callTool(connectionId, ANSWER_TOOL, { action: 'cancel', job }).catch(() => {});
  };
}

export interface TermHits {
  /** The terms the answer model suggested (Dutch and English), once written. */
  terms: string[];
  /** The name hits of those terms, best of each first. */
  hits: SymbolHit[];
  busy: boolean;
}

/**
 * For a question in plain words: the answer model writes search terms for code names,
 * then each term is looked up by name. Off without an answer model or for a name query.
 */
export function useTermHits(term: string, enabled: boolean): TermHits {
  const { id: connectionId } = useActiveConnection();
  // `for`: the question these terms belong to, so a new question reads as busy at once.
  const [state, setState] = useState<TermHits & { for: string }>({ terms: [], hits: [], busy: false, for: '' });
  useEffect(() => {
    setState({ terms: [], hits: [], busy: enabled && !!term, for: term });
    if (!enabled || !term) return undefined;
    let live = true;
    const stop = runJob(connectionId, { action: 'terms', question: term }, (raw, done) => {
      if (!done || !live) return;
      const terms = termsFrom(raw).filter((t) => t.toLowerCase() !== term.toLowerCase());
      setState({ terms, hits: [], busy: terms.length > 0, for: term });
      void Promise.all(terms.map((t) => callTool(connectionId, 'ax_search', { query: t, limit: 5 })
        .then((r) => (r.isError ? [] : searchFrom(r.structuredContent, r.text).hits))
        .catch(() => [] as SymbolHit[])))
        .then((lists) => {
          if (!live) return;
          // Round robin, so the best hit of every term comes before the second of any.
          const hits: SymbolHit[] = [];
          for (let i = 0; i < 5; i += 1) for (const list of lists) if (list[i]) hits.push(list[i]!);
          setState({ terms, hits, busy: false, for: term });
        });
    }, () => { if (live) setState({ terms: [], hits: [], busy: false, for: term }); });
    return () => { live = false; stop(); };
  }, [connectionId, term, enabled]);
  const stale = enabled && !!term && state.for !== term;
  return useMemo(() => ({ terms: stale ? [] : state.terms, hits: stale ? NO_HITS : state.hits, busy: stale || state.busy }), [stale, state]);
}

const NO_HITS: SymbolHit[] = [];

/**
 * A short written answer over the top hits, streamed as the answer model writes it.
 * Starts once `ready` (the hits settled); a new question or set of hits starts over.
 */
export function useCodeAnswer(question: string, hits: readonly SymbolHit[], ready: boolean, enabled: boolean): ModelReply & { sources: SymbolHit[]; empty: boolean } {
  const { id: connectionId } = useActiveConnection();
  const sources = useMemo(() => hits.slice(0, 6), [hits]);
  const key = sources.map((h) => h.id).join('|');
  const [reply, setReply] = useState<ModelReply & { empty: boolean }>({ phase: 'none', text: '', reaction: null, tokensPerSec: 0, empty: false });
  const current = useRef(sources);
  current.current = sources;
  useEffect(() => {
    const idle = (phase: ModelReply['phase']) => setReply({ phase, text: '', reaction: null, tokensPerSec: 0, empty: false });
    if (!enabled || !question) { idle('none'); return undefined; }
    if (!ready || current.current.length === 0) { idle(ready ? 'none' : 'checking'); return undefined; }
    idle('thinking');
    const symbols = answerSymbols(current.current);
    const evidence = codeEvidence(symbols);
    const lang = languageOf(question);
    return runJob(connectionId, { action: 'code', question, symbols }, (raw, done) => {
      const p = parsePoll(raw);
      if (!p) return;
      // Only what the hits hold is shown (rule model-answers-grounded); ax checks it too.
      const lines = finishedLines(p.text, done);
      const checked = lines.trim() ? checkAnswer(lines, evidence, question, lang) : null;
      const text = checked && (!checked.empty || done) ? checked.text : done ? checkAnswer('', evidence, question, lang).text : '';
      setReply({ phase: done ? 'done' : text ? 'streaming' : 'thinking', text, reaction: p.reaction, tokensPerSec: p.tokensPerSec, empty: done && (checked?.empty ?? true) });
    }, () => idle('failed'));
  }, [connectionId, question, ready, enabled, key]);
  return { ...reply, sources };
}

