// What ax_history adds on top of its turns, commits and chats (crates/ax-usage topic_search.rs,
// crates/ax-mcp tools.rs system_answer): the findings of a topic search (specs and rules only
// come this way), how it searched (by meaning or by words), and answers about ax itself.

import type { Evidence } from './historyEvidence.ts';

export type FindingKind = 'ask' | 'spec' | 'rule' | 'skill' | 'commit' | 'turn' | 'chat' | 'memory' | 'note' | 'doc';

export interface Finding {
  kind: FindingKind;
  id: string;
  title: string;
  snippet: string;
  atMs: number;
  project: string | null;
  path: string | null;
  score: number;
  complete: boolean;
  why: string;
}

export interface Retrieval {
  /** `semantic` or `lexical`. */
  mode: string;
  model: string;
  reranked: number;
  note: string | null;
}

/** An answer about ax itself: build, index, models, backend, server, cache, usage. */
export interface SystemAnswer {
  system: string;
  text: string;
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const str = (v: unknown): string => (typeof v === 'string' ? v : '');
const num = (v: unknown): number => (typeof v === 'number' && Number.isFinite(v) ? v : 0);
const KINDS: readonly FindingKind[] = ['ask', 'spec', 'rule', 'skill', 'commit', 'turn', 'chat', 'memory', 'note', 'doc'];

export function parseFindings(raw: unknown): Finding[] {
  if (!isRecord(raw) || !Array.isArray(raw.findings)) return [];
  return raw.findings.filter(isRecord).flatMap((f) => {
    const kind = KINDS.find((k) => k === f.kind);
    const id = str(f.id);
    if (!kind || !id) return [];
    return [{ kind, id, title: str(f.title) || id, snippet: str(f.snippet), atMs: num(f.atMs), project: str(f.project) || null, path: str(f.path) || null, score: num(f.score), complete: f.complete === true, why: str(f.why) }];
  });
}

export function parseRetrieval(raw: unknown): Retrieval | null {
  const r = isRecord(raw) && isRecord(raw.retrieval) ? raw.retrieval : null;
  if (!r || !str(r.mode)) return null;
  return { mode: str(r.mode), model: str(r.model), reranked: num(r.reranked), note: str(r.note) || null };
}

/** `text`: the tool's text reply, where ax puts the answer (structuredContent holds the facts). */
export function parseSystem(raw: unknown, text = ''): SystemAnswer | null {
  if (!isRecord(raw) || !str(raw.system)) return null;
  const answer = str(raw.text) || text.trim();
  return answer ? { system: str(raw.system), text: answer } : null;
}

/** "searched by meaning (multilingual-e5-small)", and the details for its hover. */
export function retrievalNote(r: Retrieval): { label: string; detail: string } {
  const semantic = r.mode === 'semantic';
  const label = semantic ? `searched by meaning (${r.model || 'semantic model'})` : 'searched by words';
  const detail = semantic
    ? `ax found the sources by their words, then ranked ${r.reranked} of them by meaning with ${r.model}.`
    : `ax found the sources by their words${r.model ? ` (${r.model})` : ''}.${r.note ? ` ${r.note}` : ''}`;
  return { label, detail };
}

/** Kinds only findings bring: the turns, commits, chats and memories come with the search itself. */
const OWN_KINDS: ReadonlySet<FindingKind> = new Set(['spec', 'rule', 'skill', 'note', 'doc']);
export const FINDING_KIND_NAMES: Record<string, string> = { spec: 'Spec', rule: 'Rule', skill: 'Skill', note: 'Project note', doc: 'Doc' };

/** The evidence with the findings only ax_history brings (specs, rules, skills, notes, docs) added, numbered on. */
export function withFindings(evidence: readonly Evidence[], findings: readonly Finding[], max = 4): Evidence[] {
  const seen = new Set(evidence.map((e) => `${e.memoryKind ?? e.kind}|${e.id}`));
  const out = [...evidence];
  for (const f of findings) {
    if (out.length - evidence.length >= max) break;
    if (!OWN_KINDS.has(f.kind) || seen.has(`${f.kind}|${f.id}`)) continue;
    seen.add(`${f.kind}|${f.id}`);
    out.push({
      n: out.length + 1, kind: 'memory', memoryKind: f.kind, id: f.id, atMs: f.atMs, title: f.title,
      outcome: [f.snippet, f.why ? `(${f.why})` : ''].filter(Boolean).join(' ') || null,
      session: null, project: f.project, files: f.path ? [f.path] : [], commits: [], refs: [], score: f.score,
    });
  }
  return out;
}

/** Words that may make a follow-up a question about ax itself; only then ax_history is asked first. */
const SYSTEM_HINT = /\b(gebouwd|built|build|bouw|versie|version|index(ed|eerd)?|geïndexeerd|model(len|s)?|backend|server|cache|usage|gebruik)\b/i;
export function maybeSystemQuestion(question: string): boolean {
  return SYSTEM_HINT.test(question);
}
