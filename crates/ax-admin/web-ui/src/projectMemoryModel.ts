// How `ax_project_memory` answers read for the Project memory page.

export interface NoteSummary {
  topic: string;
  description: string;
  updated: string;
  chars: number;
}

export interface NoteList {
  notes: NoteSummary[];
  folder: string;
  budgetChars: number;
}

export interface Note extends NoteSummary {
  body: string;
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const str = (v: unknown): string => (typeof v === 'string' ? v : '');
const num = (v: unknown): number => (typeof v === 'number' && Number.isFinite(v) ? v : 0);

function summary(raw: Record<string, unknown>): NoteSummary {
  return { topic: str(raw.topic), description: str(raw.description), updated: str(raw.updated), chars: num(raw.chars) };
}

/** A `list` answer; `null` when it is not one. */
export function parseNoteList(raw: unknown): NoteList | null {
  if (!isRecord(raw) || !Array.isArray(raw.notes)) return null;
  const notes = raw.notes.filter(isRecord).map(summary).filter((n) => n.topic !== '');
  return { notes, folder: str(raw.folder), budgetChars: num(raw.budgetChars) };
}

/** A `get` (or `set`) answer: the note; `null` when there is none. */
export function parseNote(raw: unknown): Note | null {
  if (!isRecord(raw) || !isRecord(raw.note)) return null;
  const note = raw.note;
  const base = summary(note);
  return base.topic ? { ...base, body: str(note.body) } : null;
}

/** Why a note is or is not in a preflight's block (`ax_project_memory action=preflight`). */
export interface NotePick {
  topic: string;
  score: number;
  matched: string[];
  shown: boolean;
  reason: 'match' | 'no_match' | 'over_budget';
  chars: number;
}

/** A `preflight` answer: the exact block an agent gets, its budget and why each note is in or out. */
export interface PreflightPreview {
  block: string;
  budgetChars: number;
  picks: NotePick[];
}

const REASONS = new Set(['match', 'no_match', 'over_budget']);

export function parsePreflight(raw: unknown): PreflightPreview | null {
  if (!isRecord(raw)) return null;
  const picks = (Array.isArray(raw.picks) ? raw.picks : []).filter(isRecord).map((p) => ({
    topic: str(p.topic),
    score: num(p.score),
    matched: Array.isArray(p.matched) ? p.matched.filter((w): w is string => typeof w === 'string') : [],
    shown: p.shown === true,
    reason: (REASONS.has(str(p.reason)) ? str(p.reason) : 'no_match') as NotePick['reason'],
    chars: num(p.chars),
  })).filter((p) => p.topic !== '');
  return { block: str(raw.block), budgetChars: num(raw.budgetChars), picks };
}

/** How full the preflight budget is: characters used, the budget, a 0–1 share and its tone. */
export function budgetUse(used: number, budget: number): { used: number; budget: number; share: number; tone: 'ok' | 'warn' | 'over' } {
  const share = budget > 0 ? used / budget : 0;
  return { used, budget, share: Math.min(1, share), tone: share > 1 ? 'over' : share > 0.8 ? 'warn' : 'ok' };
}

/** The index lines alone: what every preflight shows, whatever the prompt. */
export function indexChars(notes: readonly NoteSummary[]): number {
  return notes.reduce((n, note) => n + `- ${note.topic}: ${note.description}\n`.length, 0);
}

/** Notes whose topic or description holds every word of the filter. */
export function filterNotes(notes: readonly NoteSummary[], filter: string): NoteSummary[] {
  const words = filter.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return [...notes];
  return notes.filter((n) => {
    const hay = `${n.topic} ${n.description}`.toLowerCase();
    return words.every((w) => hay.includes(w));
  });
}

const quote = (words: readonly string[]) => words.map((w) => `"${w}"`).join(', ');

/** One line per note: why the block shows it or leaves it out, from the picks alone. */
export function explainPicks(picks: readonly NotePick[], budget: number): string[] {
  return picks.map((p) => {
    if (p.reason === 'match') return `${p.topic}: shown, because the prompt says ${quote(p.matched)} (${p.chars} characters).`;
    if (p.reason === 'over_budget') return `${p.topic}: left out, it matches ${quote(p.matched)} but its ${p.chars} characters do not fit in the ${budget} budget; the block names it so an agent can read it.`;
    return `${p.topic}: only its index line, no word of the prompt is in its topic or description.`;
  });
}

/**
 * The picks as numbered evidence for the answer model, which may only word them
 * (its answer is checked against the same evidence with `checkAnswer`).
 */
export function picksEvidence(prompt: string, picks: readonly NotePick[], budget: number): { topic: string; evidence: { n: number; kind: string; date: string; title: string; outcome: string }[] } {
  const lines = explainPicks(picks, budget);
  return {
    topic: `project memory notes for the prompt: ${prompt}`,
    evidence: picks.map((p, i) => ({ n: i + 1, kind: 'note', date: '', title: p.topic, outcome: lines[i]! })),
  };
}

/** The evidence as the text `checkAnswer` reads. */
export function picksEvidenceText(prompt: string, picks: readonly NotePick[], budget: number): string {
  return picksEvidence(prompt, picks, budget).evidence.map((e) => `[${e.n}] note ${e.title} ${e.outcome}`).join('\n') + `\n${prompt}`;
}

/** A line of a note, numbered for citations. */
export interface NoteFact {
  n: number;
  topic: string;
  /** The section heading it sits under, if any. */
  section: string | null;
  text: string;
}

const QUESTION_START = /^(wat|welke|wie|waar|waarom|hoe|wanneer|kan|mag|moet|is|zijn|what|which|who|where|why|how|when|can|may|must|should|is|are|do|does)\b/i;

/** The box holds a question (ask the memory), not a filter word. */
export function isNoteQuestion(text: string): boolean {
  const t = text.trim();
  return t.endsWith('?') || (QUESTION_START.test(t) && t.split(/\s+/).length >= 3);
}

/**
 * The numbered facts of the notes a preflight shows for the question: one per
 * line of each shown note's body in the block, with the heading it sits under.
 */
export function noteFacts(block: string, picks: readonly NotePick[]): NoteFact[] {
  const shown = new Set(picks.filter((p) => p.shown).map((p) => p.topic));
  const facts: NoteFact[] = [];
  let topic: string | null = null;
  let section: string | null = null;
  let fence = false;
  for (const raw of block.split('\n')) {
    const line = raw.trim();
    const head = /^##\s+(\S.*)$/.exec(line);
    if (head && !fence) { topic = shown.has(head[1]!.trim()) ? head[1]!.trim() : null; section = null; continue; }
    if (!topic) continue;
    if (line.startsWith('```')) { fence = !fence; continue; }
    const sub = /^#{3,6}\s+(\S.*)$/.exec(line);
    if (sub && !fence) { section = sub[1]!.trim(); continue; }
    if (!line || /^Also about this prompt/.test(line)) continue;
    facts.push({ n: facts.length + 1, topic, section, text: line.replace(/^[-*•]\s+/, '') });
  }
  return facts;
}

/** The facts as numbered evidence for the answer model, and as the text checkAnswer reads. */
export function noteEvidence(question: string, facts: readonly NoteFact[]): { history: { topic: string; evidence: { n: number; kind: string; date: string; title: string; outcome: string }[] }; text: string } {
  return {
    history: { topic: question, evidence: facts.map((f) => ({ n: f.n, kind: `note ${f.topic}`, date: '', title: f.text, outcome: f.section ?? '' })) },
    text: facts.map((f) => `[${f.n}] note ${f.topic}${f.section ? ` (${f.section})` : ''}: ${f.text}`).join('\n'),
  };
}

/** Dutch or English, from the words of the question. */
export function questionLang(text: string): 'nl' | 'en' {
  return /\b(wat|welke|wie|waar|waarom|hoe|wanneer|moet|moeten|wij|je|jij|de|het|een|van|niet|ook|bij|voor|met)\b/i.test(text) ? 'nl' : 'en';
}

/** The notes a question is about, computed by the preflight choice: shown first, then those left out for size. */
export function askedNotes(picks: readonly NotePick[]): NotePick[] {
  return picks.filter((p) => p.reason !== 'no_match').sort((a, b) => Number(b.shown) - Number(a.shown) || b.score - a.score);
}
