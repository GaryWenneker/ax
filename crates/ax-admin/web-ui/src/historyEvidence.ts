// What a History question is about, the evidence found for it, and a grounded
// answer built from that evidence: one item per piece of work, said as what was
// done, each citing its sources. Pure, so it is tested with node.

import type { ChatHit, HistoryAnswer, HistoryChat, HistoryDay, HistoryEntry, HistoryTurn, MemoryHit } from './historyModel.ts';
import { findRefs, remoteToWeb, type Ref, type RepoWeb } from './refLinks.ts';

export type Lang = 'nl' | 'en';

// Words that frame a question but name no topic, Dutch and English.
const FRAME = new Set(`
kan kun kunt je jij jou jouw u mij me mijn ik we wij ons onze in een de het het dat die dit deze er hier daar
wat wie wanneer waarom hoe welke welk waar wel niet nog al allemaal alles iets niets veel meer
met over aan op van voor naar bij tot uit om door tegen sinds betrekking aanzien opzicht
lijst lijstje opsommen opsomming noemen geven geef laat zien vertel vertellen samenvatten samenvatting overzicht
heb hebt heeft hebben had hadden ben bent is zijn was waren wordt worden werd gedaan doen deed gemaakt maken gebeurd gebeurde gebeurden gebeuren happened happen
verleden eerder vroeger ooit gisteren vandaag week maand jaar afgelopen vorige deze laatst laatste
graag even eens alsjeblieft aub dus ook nu toen dan maar en of
can could would will you your me my i we our us in a an the that this these those there here
what who when why how which where not yet already all everything something anything nothing more
with about on of for to at from since into regarding related relating concerning around
list summarise summarize summary overview tell give show name enumerate
have has had did do does done made make been is are was were be being
past before ever earlier previously yesterday today week month year last recent recently
please just also now then but and or so
`.split(/\s+/).filter(Boolean));

/**
 * Topics and their search words in both languages. A question word that holds a
 * key (also inside a Dutch compound: "geheugenopslag" holds "geheugen" and
 * "opslag") brings in its words.
 */
const TOPICS: readonly (readonly [RegExp, readonly string[]])[] = [
  [/geheugen|memor|herinner|vault|engram|onthoud|remember|recall/, ['memory', 'vault', 'remember', 'recall', 'engram', 'geheugen']],
  [/opslag|storage|store|opslaan/, ['storage', 'store', 'opslag']],
  [/zoek|search|find/, ['search', 'zoeken']],
  [/geschiedenis|history|tijdlijn|timeline/, ['history', 'timeline']],
  [/inlog|login|sign.?in|aanmeld/, ['login', 'sign-in', 'inloggen']],
  [/beveilig|security|secur/, ['security', 'beveiliging']],
  [/documentatie|docs|documentation|handleiding/, ['docs', 'documentation']],
  [/scherm|screenshot|screen/, ['screenshot', 'screen']],
  [/instelling|setting/, ['settings', 'instellingen']],
  [/sessie|session|chat|gesprek/, ['session', 'chat']],
  [/regel|rule|policy|beleid/, ['rule', 'policy']],
  [/prestatie|snelheid|performance|speed|traag|slow/, ['performance', 'speed']],
  [/fout|bug|error|crash|kapot/, ['bug', 'fix', 'error']],
  [/vertal|translat|taal|language/, ['translation', 'language']],
  [/model|llm|answer/, ['model', 'answer']],
  [/grafiek|graph|graaf/, ['graph']],
  [/bestand|file/, ['file', 'files']],
  [/test/, ['test', 'tests']],
  [/release|uitrol|deploy|publiceer|publish/, ['release', 'deploy', 'publish']],
  [/pull.?request|\bpr\b|review/, ['pull request', 'review']],
];

/** The topic of a question: its own words (frame words left out) and related search words. */
export interface Topic {
  /** The words of the question that name the topic. */
  words: string[];
  /** Search words: the topic's words and their related words, most telling first. */
  terms: string[];
}

export function topicOf(question: string): Topic {
  const words = [...new Set(question.toLowerCase().normalize('NFC').split(/[^\p{L}\p{N}._/-]+/u)
    .map((w) => w.replace(/^[._/-]+|[._/-]+$/g, ''))
    .filter((w) => w.length >= 3 && !FRAME.has(w) && !/^\d+$/.test(w)))];
  const terms: string[] = [];
  const push = (t: string) => { if (!terms.includes(t)) terms.push(t); };
  for (const w of words) {
    const hits = TOPICS.filter(([re]) => re.test(w));
    // A compound brings its parts' words first ("geheugenopslag": memory, storage); the word itself too.
    for (const [, related] of hits) push(related[0]!);
    push(w);
    for (const [, related] of hits) related.slice(1).forEach(push);
  }
  return { words, terms };
}

/** The searches to run for a topic: a handful of single words, most telling first. */
export function searchTerms(topic: Topic, max = 4): string[] {
  return topic.terms.filter((t) => !t.includes(' ')).slice(0, max);
}

// ---------- Evidence ----------

export type EvidenceKind = 'turn' | 'commit' | 'chat' | 'memory';

/** One source the answer can cite. */
export interface Evidence {
  /** Citation number, from 1, in answer order. */
  n: number;
  kind: EvidenceKind;
  /** turn memory id, commit hash, chat session, memory id. */
  id: string;
  atMs: number;
  title: string;
  outcome: string | null;
  session: string | null;
  project: string | null;
  files: string[];
  commits: string[];
  refs: Ref[];
  /** Topic words it holds. */
  score: number;
  memoryKind: string | null;
}

const norm = (s: string) => s.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, ' ').trim();
const tokens = (s: string) => new Set(norm(s).split(' ').filter((w) => w.length > 2));

/** How many topic terms `text` holds, as words or word starts ("memories" holds "memor…"). */
export function termHits(text: string, terms: readonly string[]): number {
  const t = ` ${norm(text)}`;
  let n = 0;
  for (const term of terms) {
    const stem = norm(term);
    if (!stem) continue;
    const root = stem.length > 5 ? stem.slice(0, Math.max(5, stem.length - 2)) : stem;
    if (t.includes(` ${root}`)) n++;
  }
  return n;
}

/** Near-identical texts: one holds the other, or they share most of their words. */
export function nearDuplicate(a: string, b: string): boolean {
  const na = norm(a);
  const nb = norm(b);
  if (!na || !nb) return false;
  if (na === nb) return true;
  const [short, long] = na.length < nb.length ? [na, nb] : [nb, na];
  if (short.length >= 24 && long.includes(short)) return true;
  const ta = tokens(a);
  const tb = tokens(b);
  if (ta.size < 3 || tb.size < 3) return false;
  let both = 0;
  for (const w of ta) if (tb.has(w)) both++;
  return both / Math.min(ta.size, tb.size) >= 0.8;
}

/** A chat snippet as a readable line: no half word at the start, no quotes of quotes. */
export function cleanSnippet(s: string): string {
  let t = s.replace(/\s+/g, ' ').trim();
  // A snippet often starts inside a word ("amelijk betekenen…"): drop that piece.
  // A snippet is cut from a longer text, so a lower-case start is a broken word.
  if (/^\p{Ll}/u.test(t) && t.indexOf(' ') > 0) t = t.slice(t.indexOf(' ') + 1);
  t = t.replace(/^[…."'“”\s-]+/, '');
  return t ? t[0]!.toUpperCase() + t.slice(1) : t;
}

/**
 * At most `max` characters, never cut inside a word: at a sentence end when one
 * is close, else at a word, with "…". Text that ends in "…" from the server loses
 * the broken last word first.
 */
export function shorten(text: string, max = 160): string {
  let t = text.replace(/\s+/g, ' ').trim();
  if (/(…|\.\.\.)[)\]"”']*$/.test(t)) {
    t = t.replace(/(…|\.\.\.)[)\]"”']*$/, '').trimEnd();
    const cut = t.lastIndexOf(' ');
    t = cut > 0 ? `${t.slice(0, cut).replace(/[,;:(\s-]+$/, '')}…` : `${t}…`;
  }
  if (t.length <= max) return t;
  const head = t.slice(0, max);
  const end = Math.max(head.lastIndexOf('. '), head.lastIndexOf('! '), head.lastIndexOf('? '));
  if (end >= max * 0.5) return head.slice(0, end + 1);
  const cut = head.lastIndexOf(' ');
  return `${(cut > 0 ? head.slice(0, cut) : head).replace(/[,;:(\s-]+$/, '')}…`;
}

/** The first sentence of an outcome, which says what was done. */
function firstSentence(text: string): string {
  const flat = text.replace(/\s+/g, ' ').trim();
  const end = /[.!?](\s|$)/.exec(flat);
  return end && end.index >= 20 ? flat.slice(0, end.index + 1) : flat;
}

const KIND_WEIGHT: Record<EvidenceKind, number> = { commit: 1.4, memory: 1.3, turn: 1.2, chat: 0.6 };

interface Draft extends Omit<Evidence, 'n'> { rank: number }

/**
 * The evidence for a topic from every search: turns, commits, chats and memories,
 * each once. Items that hold none of the topic's words are left out (unless
 * nothing holds them); near-identical items fold into the best one.
 */
export function gatherEvidence(
  topic: Topic,
  answers: readonly (HistoryAnswer | null)[],
  memories: readonly MemoryHit[],
  remote: string | null,
  max = 12,
): Evidence[] {
  const repo = remoteToWeb(remote);
  const terms = topic.terms.length ? topic.terms : topic.words;
  const drafts = new Map<string, Draft>();
  const put = (d: Draft) => {
    const key = `${d.kind}|${d.id}`;
    const old = drafts.get(key);
    if (!old || old.rank < d.rank) drafts.set(key, d);
  };
  const now = Math.max(0, ...answers.flatMap((a) => (a?.kind === 'search' ? a.entries.map((e) => e.atMs) : [])));
  const recency = (at: number) => (now && at ? Math.max(0, 1 - (now - at) / (90 * 86_400_000)) * 0.3 : 0);
  const entryDraft = (e: HistoryEntry): Draft => {
    const kind: EvidenceKind = e.kind === 'commit' ? 'commit' : 'turn';
    const text = `${e.title} ${e.outcome ?? ''} ${e.files.join(' ')}`;
    const score = termHits(text, terms);
    return {
      kind, id: e.id, atMs: e.atMs, title: e.title, outcome: e.outcome, session: null, project: null,
      files: e.files, commits: e.commits, refs: findRefs(`${e.title} ${e.outcome ?? ''}`, repo), score, memoryKind: null,
      rank: score * 2 + KIND_WEIGHT[kind] + recency(e.atMs),
    };
  };
  const chatDraft = (c: ChatHit): Draft => {
    const title = cleanSnippet(c.snippet);
    const score = termHits(title, terms);
    return {
      kind: 'chat', id: `${c.session}|${c.atMs}`, atMs: c.atMs, title, outcome: null, session: c.session || null, project: c.project || null,
      files: [], commits: [], refs: findRefs(c.snippet, repo), score, memoryKind: null,
      rank: score * 2 + KIND_WEIGHT.chat + recency(c.atMs),
    };
  };
  for (const a of answers) {
    if (a?.kind !== 'search') continue;
    a.entries.forEach((e) => put(entryDraft(e)));
    a.chats.forEach((c) => put(chatDraft(c)));
  }
  for (const m of memories) {
    const kind: EvidenceKind = m.kind === 'turn' ? 'turn' : 'memory';
    const score = termHits(`${m.title} ${m.excerpt}`, terms);
    put({
      kind, id: m.id, atMs: m.createdAt ?? 0, title: m.title, outcome: m.excerpt && m.excerpt !== m.title ? m.excerpt : null,
      session: null, project: null, files: [], commits: [], refs: findRefs(`${m.title} ${m.excerpt}`, repo), score,
      memoryKind: m.kind, rank: score * 2 + KIND_WEIGHT[kind] + (m.byMeaning ? 0.4 : 0) + recency(m.createdAt ?? 0),
    });
  }
  let list = [...drafts.values()];
  const relevant = list.filter((d) => d.score > 0);
  if (relevant.length > 0) list = relevant;
  list.sort((a, b) => b.rank - a.rank || b.atMs - a.atMs);
  const kept: Draft[] = [];
  for (const d of list) {
    const twin = kept.find((k) => nearDuplicate(k.title, d.title) || (k.outcome && d.outcome && nearDuplicate(k.outcome, d.outcome)));
    if (twin) {
      // The folded item still lends its files and commits.
      for (const f of d.files) if (!twin.files.includes(f)) twin.files.push(f);
      for (const c of d.commits) if (!twin.commits.includes(c)) twin.commits.push(c);
      continue;
    }
    kept.push({ ...d, files: [...d.files], commits: [...d.commits] });
    if (kept.length >= max) break;
  }
  return kept.map(({ rank: _rank, ...d }, i) => ({ ...d, n: i + 1 }));
}

// ---------- The answer ----------

/** One line of the answer: what was done, and the sources that say so. */
export interface AnswerItem {
  text: string;
  cites: number[];
  atMs: number;
}

/** What an evidence item says was done, as one readable line. */
export function doneLine(e: Evidence): string {
  const subject = e.title.replace(/\s*Co-Authored-By:.*$/i, '').trim();
  switch (e.kind) {
    case 'commit': return shorten(subject, 140);
    case 'turn': return shorten(e.outcome ? firstSentence(e.outcome) : subject, 160);
    case 'memory': return shorten(subject, 140);
    case 'chat': return shorten(subject, 140);
  }
}

/**
 * The items of the answer: a turn and the commits it made are one item; every
 * other source is its own item, newest first, near-identical lines folded.
 */
export function answerItems(evidence: readonly Evidence[], max = 8): AnswerItem[] {
  const byHash = new Map<string, Evidence>();
  for (const e of evidence) if (e.kind === 'commit') byHash.set(e.id.slice(0, 7), e);
  const used = new Set<number>();
  // A commit a turn made is cited with that turn, not on its own.
  const claimed = new Set(evidence.filter((e) => e.kind === 'turn').flatMap((e) => e.commits.map((c) => c.slice(0, 7))));
  const items: AnswerItem[] = [];
  for (const e of evidence) {
    if (used.has(e.n)) continue;
    if (e.kind === 'commit' && claimed.has(e.id.slice(0, 7))) continue;
    used.add(e.n);
    const cites = [e.n];
    for (const c of e.commits) {
      const commit = byHash.get(c.slice(0, 7));
      if (commit && !used.has(commit.n)) { used.add(commit.n); cites.push(commit.n); }
    }
    const text = doneLine(e);
    const twin = items.find((i) => nearDuplicate(i.text, text));
    if (twin) { twin.cites.push(...cites); continue; }
    items.push({ text, cites, atMs: e.atMs });
    if (items.length >= max) break;
  }
  return items;
}

/** The sentence above the items, in the question's language. */
export function answerIntro(topic: Topic, items: readonly AnswerItem[], lang: Lang): string {
  const about = topic.words.slice(0, 3).join(', ');
  if (items.length === 0) {
    return lang === 'nl'
      ? `Ik vond niets over ${about || 'deze vraag'}. Probeer andere woorden, of kies All time.`
      : `I found nothing about ${about || 'this question'}. Try other words, or choose All time.`;
  }
  return lang === 'nl'
    ? `Dit is wat er ${about ? `over ${about} ` : ''}gedaan is, met de bronnen erbij:`
    : `This is what was done${about ? ` about ${about}` : ''}, with the sources:`;
}

/** The evidence as the answer model reads it: numbered, with a date. */
export function evidenceForModel(topic: Topic, evidence: readonly Evidence[]): Record<string, unknown> {
  const day = (ms: number) => (ms ? new Date(ms).toISOString().slice(0, 10) : '');
  return {
    topic: topic.words.join(' '),
    evidence: evidence.map((e) => ({ n: e.n, kind: e.memoryKind ?? e.kind, date: day(e.atMs), title: doneLine(e), outcome: e.outcome ? shorten(e.outcome, 220) : '' })),
  };
}

/** A line of the model's answer: a bullet with its citations, or a paragraph. */
export interface ModelLine {
  bullet: boolean;
  text: string;
  cites: number[];
}

/**
 * The model's Markdown read as lines: bullets keep their `[n]` citations apart
 * (numbers that are no evidence are dropped), other lines are paragraphs.
 * `null` when it holds no bullet, so the page shows the Markdown as it is.
 */
export function parseModelAnswer(text: string, known: number): ModelLine[] | null {
  const lines: ModelLine[] = [];
  for (const raw of text.split('\n')) {
    const line = raw.trim();
    if (!line) continue;
    const bullet = /^([-*•]|\d+[.)])\s+/.test(line);
    let body = line.replace(/^([-*•]|\d+[.)])\s+/, '');
    const cites: number[] = [];
    body = body.replace(/\s*\[(\d+(?:\s*[,;]\s*\d+)*)\]/g, (_m, nums: string) => {
      for (const n of nums.split(/[,;]/).map((x) => Number(x.trim()))) if (n >= 1 && n <= known && !cites.includes(n)) cites.push(n);
      return '';
    }).trim();
    if (body) lines.push({ bullet, text: body, cites });
  }
  return lines.some((l) => l.bullet) ? lines : null;
}

/** The remote a History answer carries, from the first answer that has one. */
export function remoteOf(raws: readonly unknown[]): string | null {
  for (const r of raws) {
    const remote = r && typeof r === 'object' ? (r as Record<string, unknown>).remote : null;
    if (typeof remote === 'string' && remote) return remote;
  }
  return null;
}

export type { RepoWeb };

// ---------- The result lists under the answer ----------

/** A title that is client markup (`<relay from=…>`, `<project_claude_message …>`): the text after the tags, or null when there is none. */
export function cleanTitle(title: string): string | null {
  const t = title.trim();
  if (!t.startsWith('<')) return t;
  const text = t.replace(/<[^>]*>?/g, ' ').replace(/\s+/g, ' ').trim();
  return text.length >= 4 ? text : null;
}

const isCandidate = (m: MemoryHit) => /^candidate\b/i.test(m.title) || m.kind === 'candidate';

/**
 * The memories to list under an answer: inside the period (when one applies),
 * markup titles cleaned or dropped, then by relevance to the topic; confirmed
 * memories before unconfirmed "Candidate:" ones.
 */
export function rankMemories(memories: readonly MemoryHit[], topic: Topic, sinceMs: number | null, untilMs: number | null): MemoryHit[] {
  const terms = topic.terms.length ? topic.terms : topic.words;
  return memories
    .filter((m) => m.createdAt === null || ((sinceMs === null || m.createdAt >= sinceMs) && (untilMs === null || m.createdAt <= untilMs)))
    .map((m) => ({ m, title: cleanTitle(m.title) }))
    .filter((x): x is { m: MemoryHit; title: string } => x.title !== null)
    .map(({ m, title }, i) => ({ m: { ...m, title, excerpt: m.excerpt.trim().startsWith('<') ? (cleanTitle(m.excerpt) ?? '') : m.excerpt }, i, hits: termHits(`${title} ${m.excerpt}`, terms) }))
    .sort((a, b) => Number(isCandidate(a.m)) - Number(isCandidate(b.m)) || b.hits - a.hits || a.i - b.i)
    .map((x) => x.m);
}

/** The chat hits to list: inside the period, readable, by relevance, near-identical ones once. */
export function rankChats(chats: readonly ChatHit[], topic: Topic, sinceMs: number | null, untilMs: number | null): ChatHit[] {
  const terms = topic.terms.length ? topic.terms : topic.words;
  const kept: ChatHit[] = [];
  const ranked = chats
    .filter((c) => (sinceMs === null || c.atMs >= sinceMs) && (untilMs === null || c.atMs <= untilMs))
    .map((c, i) => ({ c: { ...c, snippet: cleanSnippet(cleanTitle(c.snippet) ?? '') }, i }))
    .filter((x) => x.c.snippet.length > 0)
    .map((x) => ({ ...x, hits: termHits(x.c.snippet, terms) }))
    .sort((a, b) => b.hits - a.hits || a.i - b.i);
  for (const { c } of ranked) if (!kept.some((k) => nearDuplicate(k.snippet, c.snippet))) kept.push(c);
  return kept;
}

/**
 * The evidence of a period without a topic ("what did I do yesterday?"): its
 * chats (title, latest answer) and commits, the busiest chats and newest commits
 * first, near-identical ones once, numbered for citations.
 */
export function overviewEvidence(days: readonly HistoryDay[], remote: string | null, max = 12): Evidence[] {
  const repo = remoteToWeb(remote);
  const chats = new Map<string, { chat: HistoryChat; turns: HistoryTurn[] }>();
  const out: (Omit<Evidence, 'n'> & { rank: number })[] = [];
  for (const d of days) {
    for (const c of d.chats) {
      const key = `${c.project}|${c.session}`;
      const old = chats.get(key);
      if (old) old.turns.push(...c.turns);
      else chats.set(key, { chat: c, turns: [...c.turns] });
    }
    for (const c of d.commits) {
      out.push({ kind: 'commit', id: c.hash, atMs: c.atMs, title: c.subject, outcome: null, session: null, project: c.folder, files: [], commits: [], refs: findRefs(c.subject, repo), score: 0, memoryKind: null, rank: 1 + c.atMs / 1e13 });
    }
  }
  for (const { chat, turns } of chats.values()) {
    const sorted = [...turns].sort((a, b) => b.atMs - a.atMs);
    const last = sorted[0];
    if (!last) continue;
    const request = cleanTitle(sorted.find((t) => t.request.trim())?.request ?? '') ?? '';
    const title = chat.title?.trim() || shorten(request, 120) || 'Chat';
    const answer = sorted.find((t) => t.answer?.trim())?.answer ?? null;
    out.push({
      kind: 'chat', id: `${chat.session}|${last.atMs}`, atMs: last.atMs, title, outcome: answer ? shorten(answer, 220) : null,
      session: chat.session || null, project: chat.sourceDir ?? chat.project, files: [], commits: [], refs: findRefs(`${title} ${answer ?? ''}`, repo),
      score: 0, memoryKind: null, rank: 1.2 + Math.min(turns.length, 10) / 10 + last.atMs / 1e13,
    });
  }
  out.sort((a, b) => b.rank - a.rank);
  const kept: typeof out = [];
  for (const e of out) {
    if (kept.some((k) => nearDuplicate(k.title, e.title))) continue;
    kept.push(e);
    if (kept.length >= max) break;
  }
  return kept.map(({ rank: _rank, ...e }, i) => ({ ...e, n: i + 1 }));
}

/**
 * The model's lines that may be shown: bullets that cite at least one source;
 * other lines only beside such bullets. Null when no bullet survives, so the
 * page shows its own answer instead.
 */
export function validModelLines(lines: readonly ModelLine[] | null): ModelLine[] | null {
  if (!lines) return null;
  const bullets = lines.filter((l) => l.bullet && l.cites.length > 0);
  if (bullets.length === 0) return null;
  const firstPara = lines.find((l) => !l.bullet && !/\d/.test(l.text));
  return firstPara ? [firstPara, ...bullets] : bullets;
}

/** The evidence as the text a model answer is checked against: every number, name, file, hash and ref it holds. */
export function evidenceText(evidence: readonly Evidence[]): string {
  const day = (ms: number) => (ms ? new Date(ms).toISOString().slice(0, 10) : '');
  return evidence.map((e) => `[${e.n}] ${day(e.atMs)} ${e.kind} ${e.title} ${e.outcome ?? ''} ${e.id} ${e.files.join(' ')} ${e.commits.join(' ')} ${e.refs.map((r) => r.label).join(' ')}`).join('\n');
}
