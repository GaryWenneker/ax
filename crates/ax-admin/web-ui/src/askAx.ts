// Ask ax anything about the project, grounded: a question is routed to the
// kinds of questions ax can really answer (intents), each intent to the real
// ax tools that gather its evidence, and a model only words that evidence
// (checked with checkAnswer). Deterministic patterns first (Dutch and English);
// the model may only pick from the same list. Pure, tested with node.

import { questionBounds } from './historyTime.ts';

export type IntentId =
  | 'activity' | 'files' | 'time' | 'commit' | 'session' | 'memory' | 'notes'
  | 'code' | 'rules' | 'calls' | 'status' | 'specs';

export interface Intent {
  id: IntentId;
  /** What it answers, for the model's constrained choice and for "what ax can answer". */
  about: string;
  /** Example questions, Dutch and English. */
  examples: { nl: string; en: string };
}

export const INTENTS: readonly Intent[] = [
  { id: 'activity', about: 'what was done in a period: chats, requests, answers and commits', examples: { nl: 'Wat heb ik gisteren gedaan?', en: 'What did we do last week?' } },
  { id: 'files', about: 'which files changed in a period', examples: { nl: 'Welke bestanden zijn vandaag aangepast?', en: 'Which files changed this week?' } },
  { id: 'time', about: 'how much time was spent in a period', examples: { nl: 'Hoeveel tijd heb ik gisteren besteed?', en: 'How much time did I spend today?' } },
  { id: 'commit', about: 'a commit, pull request, issue or work item', examples: { nl: 'Wat zat er in commit 5cfaca1?', en: 'What did PR #42 change?' } },
  { id: 'session', about: 'chats and sessions with agents', examples: { nl: 'Welke chats liepen er vandaag?', en: 'Which sessions ran today?' } },
  { id: 'memory', about: 'decisions, fixes, lessons and memories in the vault', examples: { nl: 'Wat hebben we besloten over de opslag?', en: 'What did we decide about storage?' } },
  { id: 'notes', about: 'the project memory notes an agent gets', examples: { nl: 'Wat staat er in het projectgeheugen over releases?', en: 'What do the project notes say about releases?' } },
  { id: 'code', about: 'code: where something is, how it works, who calls it, what a change breaks', examples: { nl: 'Wie roept record_payment aan?', en: 'Where is the ledger total computed?' } },
  { id: 'rules', about: 'the rules and skills that apply', examples: { nl: 'Welke regels gelden voor de admin?', en: 'Which rules apply to AX Admin?' } },
  { id: 'calls', about: 'tool calls: usage, savings, costs and failures', examples: { nl: 'Welke tool calls zijn vandaag mislukt?', en: 'How many tokens did ax save this month?' } },
  { id: 'status', about: 'the index, models and ax status', examples: { nl: 'Is de index bijgewerkt?', en: 'Which models are active?' } },
  { id: 'specs', about: 'specs, plans and artifacts', examples: { nl: 'Welke specs zijn goedgekeurd?', en: 'Which plans are open?' } },
];

const PATTERNS: Record<IntentId, RegExp> = {
  time: /\bhoeveel\s+(tijd|uur|uren|minuten)\b|\b(tijd|uren)\s+(besteed|benut|gewerkt|gespendeerd)|\bhow\s+(much|long)\s+(time|hours?)?\b.*\b(spen[dt]|work(ed)?|take|took)\b|\btime\s+spent\b/i,
  files: /\b(welke|which|what)\s+(bestanden|files?|bestand)\b|\b(bestanden|files)\b.*\b(aangepast|gewijzigd|veranderd|bewerkt|toegevoegd|verwijderd|changed|modified|touched|edited|added|deleted)\b|\b(gewijzigde|aangepaste|changed|modified)\s+(bestanden|files)\b/i,
  commit: /\b(?=[0-9a-f]*\d)(?=[0-9a-f]*[a-f])[0-9a-f]{7,40}\b|\bcommits?\b|\bpull\s*requests?\b|\bPR\s*#?\d+|\bmerge\s*requests?\b|\bwork\s*items?\b|\bAB#\d+|\bissue\s*#?\d+|(^|\s)#\d+\b/i,
  session: /\b(chats?|sessies?|sessions?|gesprekk?en|gesprek|conversations?)\b/i,
  memory: /\b(besluit|besluiten|besloten|beslissing(en)?|decid(ed|e)|decisions?|geheugen|memor(y|ies)|vault|onthouden|remember(ed)?|lessen|les|lessons?|fixes|engrams?)\b/i,
  notes: /\b(project\s*memory|projectgeheugen|project\s*notes?|notities?|MEMORY\.md|\.ax\/memory)\b/i,
  code: /\b(waar\s+(staat|zit|wordt|is)|where\s+(is|are|does)|hoe\s+werkt|how\s+does|how\s+is|wie\s+roept|roept.*aan|who\s+calls|callers?|aanroep(en|ers)?|impact|wat\s+breekt|what\s+breaks|functie|function|class|klasse|symbol|module|methode|method)\b|`[^`]+`|\b[a-z]+_[a-z0-9_]+\b|\b[a-z]+[A-Z][A-Za-z0-9]+\b|\b\w+::\w+/,
  rules: /\b(regels?|rules?|policy|policies|beleid|skills?|conventies?|conventions?|mag\s+ik|is\s+it\s+allowed|allowed\s+to)\b/i,
  calls: /\b(tool\s*calls?|call\s*log|tools?\s+(gebruikt|used)|tool\s*(gebruik|usage)|savings?|besparing(en)?|bespaard|saved|tokens?|mislukt(e)?|failed|failures?|errors?|fouten|kosten|costs?)\b/i,
  status: /\b(index|status|welk(e)?\s+model(len)?|which\s+models?|models?\s+(actief|active)|up\s*to\s*date|bijgewerkt|stale|verouderd|versie|version)\b/i,
  specs: /\b(specs?|specificaties?|plannen|plans?|artifacts?|artefacten|goedgekeurd|approved)\b/i,
  activity: /\b(wat\s+(heb|hebben|heeft)\s+(ik|we|je|jij)|what\s+did\s+(i|we|you)|gedaan|worked\s+on|activiteit(en)?|activit(y|ies)|overzicht|overview|samenvatting|summary)\b/i,
};

/**
 * The intents a question is about, most specific first; empty when none fits.
 * A period alone ("gisteren?") is activity. Several intents combine.
 */
export function classify(question: string, now = Date.now()): IntentId[] {
  const q = question.trim();
  if (!q) return [];
  const out = (Object.keys(PATTERNS) as IntentId[]).filter((id) => PATTERNS[id].test(q));
  // Time and files are activity questions answered more precisely: drop the generic one then.
  const set = new Set(out);
  if ((set.has('time') || set.has('files')) && set.has('activity')) set.delete('activity');
  // "chat" in "what did I do in my chats" is activity, not a list of sessions.
  if (set.has('activity') && set.has('session')) set.delete('session');
  // Rules about tokens/cost words are rarely meant; a hash-looking word in code is a symbol.
  if (set.size === 0 && questionBounds(q, now)?.period && questionBounds(q, now)!.period !== 'all') set.add('activity');
  const order = INTENTS.map((i) => i.id);
  return [...set].sort((a, b) => order.indexOf(a) - order.indexOf(b));
}

/** One call to a real ax tool. */
export interface ToolCall {
  intent: IntentId;
  tool: string;
  args: Record<string, unknown>;
  /** The source's name on its chip. */
  label: string;
  /** What its items are called on the chip. */
  unit: string;
}

/** Code names a question mentions: `backticked`, snake_case, camelCase, a::b. */
export function symbolsIn(question: string): string[] {
  const out: string[] = [];
  for (const m of question.matchAll(/`([^`]+)`|\b([A-Za-z]+(?:_[A-Za-z0-9]+)+)\b|\b([a-z]+[A-Z][A-Za-z0-9]+)\b|\b(\w+::\w+(?:::\w+)*)\b/g)) {
    const s = (m[1] ?? m[2] ?? m[3] ?? m[4] ?? '').trim();
    if (s && !out.includes(s)) out.push(s);
  }
  return out;
}

const HASH = /\b(?=[0-9a-f]*\d)(?=[0-9a-f]*[a-f])[0-9a-f]{7,40}\b/i;
const REF = /\b(?:PR|pull\s*request|issue|AB)\s*#?\s*(\d+)\b|(?:^|\s)#(\d+)\b/i;

/** Days "recently" and "als laatste" look back. */
const RECENT_DAYS = 7;
const RECENT = /\b(als\s+laatste|laatst|recent(elijk|ly)?|latest|last\s+(changed|modified|edited))\b/i;

/** Intents History answers: what was done, changed, committed, or in which chat. */
const HISTORY_ASKS: readonly IntentId[] = ['activity', 'files', 'time', 'commit', 'session'];

/**
 * Whether a question typed into Code Search asks about history (recently changed
 * files, what happened, who did what) rather than about code: then ax answers it
 * from history, and symbol matches are no answer to it.
 */
export function isHistoryQuestion(question: string, now = Date.now()): boolean {
  const intents = classify(question, now);
  return intents.length > 0 && !intents.includes('code') && intents.some((i) => HISTORY_ASKS.includes(i));
}

/** The ax tool calls that gather the evidence for the intents, with the period the question names. */
export function planCalls(intents: readonly IntentId[], question: string, now = Date.now()): ToolCall[] {
  const named = questionBounds(question, now);
  const bounds: Record<string, string> = named && named.since && named.until ? { since: named.since, until: named.until } : {};
  // A period question without a period means today for activity-like intents.
  const today = new Date(now);
  const day = `${today.getFullYear()}-${String(today.getMonth() + 1).padStart(2, '0')}-${String(today.getDate()).padStart(2, '0')}`;
  // "Welke bestanden zijn als laatste aangepast?": the last week, not only today.
  const recent = new Date(now - RECENT_DAYS * 24 * 60 * 60 * 1000);
  const weekAgo = `${recent.getFullYear()}-${String(recent.getMonth() + 1).padStart(2, '0')}-${String(recent.getDate()).padStart(2, '0')}`;
  const period = named ? bounds : RECENT.test(question) ? { since: weekAgo, until: day } : { since: day, until: day };
  const calls: ToolCall[] = [];
  const symbols = symbolsIn(question);
  for (const intent of intents) {
    switch (intent) {
      case 'activity': case 'time': case 'files':
        if (!calls.some((c) => c.tool === 'ax_history' && !('query' in c.args) && !('id' in c.args))) {
          calls.push({ intent, tool: 'ax_history', args: { limit: 200, format: 'json', ...period }, label: 'History', unit: 'lines' });
        }
        break;
      case 'commit': {
        const hash = HASH.exec(question)?.[0];
        const ref = REF.exec(question);
        if (hash) calls.push({ intent, tool: 'ax_history', args: { id: hash, diffChars: 4000 }, label: 'Commit', unit: 'lines' });
        else calls.push({ intent, tool: 'ax_history', args: { query: ref ? `#${ref[1] ?? ref[2]}` : question, limit: 20, format: 'json', ...bounds }, label: 'History', unit: 'lines' });
        break;
      }
      case 'session':
        calls.push({ intent, tool: 'ax_sessions', args: { action: 'list', limit: 20 }, label: 'Sessions', unit: 'sessions' });
        break;
      case 'memory':
        calls.push({ intent, tool: 'ax_recall', args: { query: question, limit: 10, ...bounds }, label: 'Memories', unit: 'memories' });
        break;
      case 'notes':
        calls.push({ intent, tool: 'ax_project_memory', args: { action: 'preflight', prompt: question }, label: 'Project memory', unit: 'notes' });
        break;
      case 'code': {
        const sym = symbols[0];
        if (sym && /\b(wie\s+roept|roept.*aan|who\s+calls|callers?|aanroep)/i.test(question)) calls.push({ intent, tool: 'ax_callers', args: { symbol: sym }, label: 'Callers', unit: 'callers' });
        else if (sym && /\b(impact|wat\s+breekt|what\s+breaks|blast)/i.test(question)) calls.push({ intent, tool: 'ax_impact', args: { symbol: sym, limit: 20 }, label: 'Impact', unit: 'symbols' });
        else if (sym) calls.push({ intent, tool: 'ax_search', args: { query: sym, limit: 10 }, label: 'Code', unit: 'symbols' });
        calls.push({ intent, tool: 'ax_explore', args: { query: question, limit: 5 }, label: 'Code', unit: 'snippets' });
        break;
      }
      case 'rules':
        calls.push({ intent, tool: 'ax_rules', args: { prompt: question }, label: 'Rules', unit: 'rules' });
        break;
      case 'calls':
        calls.push({ intent, tool: 'ax_logs', args: { limit: 100 }, label: 'Call log', unit: 'calls' });
        if (/\b(savings?|besparing|bespaard|saved|tokens?|kosten|costs?)\b/i.test(question)) calls.push({ intent, tool: 'ax_tool_economics', args: {}, label: 'Usage', unit: 'lines' });
        break;
      case 'status':
        calls.push({ intent, tool: 'ax_status', args: {}, label: 'Status', unit: 'lines' });
        break;
      case 'specs':
        calls.push({ intent, tool: 'ax_specs', args: { action: 'list' }, label: 'Specs', unit: 'specs' });
        break;
    }
  }
  return calls;
}

/** What one tool answered: its text and structured content. */
export interface ToolResult {
  call: ToolCall;
  text: string;
  structured: unknown;
  error: string | null;
}

/** A numbered fact from a tool's own output. */
export interface Fact {
  n: number;
  source: string;
  intent: IntentId;
  text: string;
}

/** A source chip under the answer: "History · 12 lines". */
export interface SourceChip {
  label: string;
  count: number;
  unit: string;
  tool: string;
  error: string | null;
  /** The exact calls behind the chip, with what each returned. */
  calls: { tool: string; args: Record<string, unknown>; text: string; error: string | null }[];
}

const MAX_FACTS_PER_CALL = 14;
const MAX_FACT_CHARS = 260;

function clip(line: string): string {
  if (line.length <= MAX_FACT_CHARS) return line;
  const cut = line.lastIndexOf(' ', MAX_FACT_CHARS);
  return `${line.slice(0, cut > 0 ? cut : MAX_FACT_CHARS)} …`;
}

/**
 * The fact lines of a tool's text: headings, notices, JSON and source listings
 * left out (a source section runs to the next heading); list markers dropped.
 */
export function factLines(text: string): string[] {
  const out: string[] = [];
  let inSource = false;
  let inFence = false;
  for (const raw of text.split('\n')) {
    const line = raw.replace(/\s+/g, ' ').trim();
    if (line.startsWith('```')) { inFence = !inFence; continue; }
    if (inFence || !line) continue;
    if (/^#{1,6}\s/.test(line)) { inSource = /\b(source|code|snippet)s?\b/i.test(line); continue; }
    if (inSource) continue;
    if (/^[-=*_]{3,}$/.test(line) || /^\[ax\]/.test(line) || /^[[{]/.test(line)) continue;
    out.push(clip(line.replace(/^[-*•]\s+/, '')));
  }
  return out;
}

const isRec = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const s = (v: unknown) => (typeof v === 'string' ? v.trim() : '');

/** Facts read from a tool's structured answer where its text is not made for reading. */
export function structuredFacts(tool: string, raw: unknown): string[] | null {
  if (!isRec(raw)) return null;
  if (tool === 'ax_rules' && Array.isArray(raw.rules)) {
    return raw.rules.filter(isRec).map((r) => {
      const level = s(r.level);
      const about = s(r.description) || s(r.title) || s(r.body).split('\n').map((l) => l.replace(/^#+\s*/, '').trim()).find(Boolean) || '';
      return clip(`${s(r.id) || s(r.name)}${level ? ` (${level})` : ''}${about ? `: ${about}` : ''}`);
    }).filter((l) => l.length > 0);
  }
  if (tool === 'ax_specs' && Array.isArray(raw.specs)) {
    return raw.specs.filter(isRec).map((r) => clip(`${s(r.id)}${s(r.status) ? ` (${s(r.status)})` : ''}${s(r.title) ? `: ${s(r.title)}` : ''}`));
  }
  return null;
}

/**
 * The facts of all tool results, numbered across them, and a chip per source.
 * A fact is a line of a tool's own output: nothing is added.
 */
export function gatherFacts(results: readonly ToolResult[]): { facts: Fact[]; sources: SourceChip[] } {
  const facts: Fact[] = [];
  const sources: SourceChip[] = [];
  for (const r of results) {
    const lines = r.error ? [] : (structuredFacts(r.call.tool, r.structured) ?? factLines(r.text));
    // The chip counts the facts the answer rests on, not what a tool happens to return in bulk.
    const kept = lines.slice(0, MAX_FACTS_PER_CALL).filter((l) => !facts.some((f) => f.text === l));
    const chip = sources.find((s) => s.label === r.call.label);
    const count = kept.length;
    const call = { tool: r.call.tool, args: r.call.args, text: r.text.length > 20_000 ? `${r.text.slice(0, 20_000)}\n…` : r.text, error: r.error };
    if (chip) { chip.count += count; chip.calls.push(call); if (!r.error) chip.error = null; }
    else sources.push({ label: r.call.label, count, unit: 'facts', tool: r.call.tool, error: r.error, calls: [call] });
    for (const line of lines.slice(0, MAX_FACTS_PER_CALL)) {
      if (facts.some((f) => f.text === line)) continue;
      facts.push({ n: facts.length + 1, source: r.call.label, intent: r.call.intent, text: line });
    }
  }
  return { facts, sources };
}

/** The facts as the numbered evidence the answer model reads (ax_answer `history`). */
export function factsForModel(question: string, facts: readonly Fact[]): { topic: string; evidence: { n: number; kind: string; date: string; title: string; outcome: string }[] } {
  return { topic: question, evidence: facts.map((f) => ({ n: f.n, kind: f.source, date: '', title: f.text, outcome: '' })) };
}

/** The facts as the text checkAnswer reads. */
export function factsText(facts: readonly Fact[]): string {
  return facts.map((f) => `[${f.n}] ${f.source}: ${f.text}`).join('\n');
}

/** A chip's text: "History · 12 lines". */
export function chipText(s: SourceChip): string {
  return s.error ? `${s.label} · not available` : `${s.label} · ${s.count} ${s.count === 1 ? s.unit.replace(/s$/, '') : s.unit}`;
}

/** What ax can answer, for a question no intent fits: never a guess. */
export function whatAxCanAnswer(lang: 'nl' | 'en'): { intro: string; examples: string[] } {
  return {
    intro: lang === 'nl'
      ? 'Daar heeft ax geen gegevens voor. Dit kun je wel vragen:'
      : 'ax has no data for that. These are questions it can answer:',
    examples: INTENTS.map((i) => i.examples[lang]),
  };
}

/** Intents the History search itself answers; the rest goes to Ask ax's own tools. */
const HISTORY_INTENTS: ReadonlySet<IntentId> = new Set(['activity', 'files', 'time', 'commit', 'session', 'memory']);

/** A question History should hand to Ask ax: it is only about code, rules, calls, status, specs or notes. */
export function isAskAxQuestion(question: string, now = Date.now()): boolean {
  const intents = classify(question, now);
  return intents.length > 0 && intents.every((i) => !HISTORY_INTENTS.has(i));
}

// ---------- Follow-ups that only refine ----------

/** Praise, thanks, refinement and when-words: no topic of their own (mirrors ax-usage system_ask). */
const NO_TOPIC = /^(heel|erg|echt|leuk|mooi|goed|prima|super|top|geweldig|fijn|bedankt|dank|thanks?|thank you|nice|great|cool|awesome|perfect|maar|but|ik|i|bedoel(d)?|mean(t)?|natuurlijk|of|course|obviously|nee|no|ja|yes|oke?|okay|sorry|hoe|how|laat|late|wanneer|when|what|wat|time|tijd(stip)?|precies|exact(ly)?|dan|then|de|het|een|the|a|is|was|en|and|dus|so|toch|wel|nou|well)$/i;

/** Whether a message holds no topic of its own ("heel erg leuk, maar ik bedoel natuurlijk hoe laat."). */
export function isContentless(text: string): boolean {
  const words = text.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean);
  return words.length > 0 && words.every((w) => NO_TOPIC.test(w));
}

/**
 * The question to route and send: a follow-up with no topic of its own carries
 * the previous question along, so it gets that question's intent and sources.
 * Also pass `previous` to ax_history, which applies the same rule.
 */
export function withPrevious(question: string, previous: string | null | undefined): string {
  const p = previous?.trim();
  return p && isContentless(question) ? `${p} ${question.trim()}` : question.trim();
}
