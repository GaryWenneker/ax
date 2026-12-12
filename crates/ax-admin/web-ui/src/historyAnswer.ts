// A short written answer to a History question, built from what was found:
// the chats, commits and memories. ax has no model that writes text; the
// answer only says what the results hold, in the language of the question.

import type { HistoryAnswer, HistoryDay, MemoryHit } from './historyModel';

export type Lang = 'nl' | 'en';

const DUTCH = /\b(wat|wie|wanneer|waarom|hoe|welke|waar|heb|hebben|ik|je|jij|we|wij|de|het|een|er|is|zijn|gedaan|gemaakt|gisteren|eergisteren|vandaag|vorige|deze|afgelopen|week|maand|dagen|over|aan|mijn|onze)\b/gi;
const ENGLISH = /\b(what|who|when|why|how|which|where|did|do|does|have|has|i|you|we|the|a|an|is|are|was|were|done|made|yesterday|today|last|this|past|week|month|days|about|on|my|our)\b/gi;

/** The language of the question: Dutch when it has more Dutch words than English ones. */
export function languageOf(text: string): Lang {
  const nl = text.match(DUTCH)?.length ?? 0;
  const en = text.match(ENGLISH)?.length ?? 0;
  return nl > en ? 'nl' : 'en';
}

const longDay = (day: string, lang: Lang) =>
  new Date(`${day}T12:00:00`).toLocaleDateString(lang === 'nl' ? 'nl-NL' : 'en-GB', { weekday: 'long', day: 'numeric', month: 'long' });
const shortDate = (ms: number, lang: Lang) =>
  new Date(ms).toLocaleDateString(lang === 'nl' ? 'nl-NL' : 'en-GB', { day: 'numeric', month: 'long' });

/** "a", "a and b", "a, b and c". */
export function joinList(items: readonly string[], lang: Lang): string {
  const and = lang === 'nl' ? 'en' : 'and';
  if (items.length <= 1) return items[0] ?? '';
  return `${items.slice(0, -1).join(', ')} ${and} ${items[items.length - 1]}`;
}

const quote = (s: string, max = 70) => {
  const one = s.replace(/\s+/g, ' ').trim();
  return `“${one.length > max ? `${one.slice(0, max - 1).trimEnd()}…` : one}”`;
};

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

function overview(days: readonly HistoryDay[], lang: Lang): string[] {
  const nl = lang === 'nl';
  if (days.length === 0) return [nl ? 'In die periode vond ik geen chats of commits.' : 'I found no chats or commits in that period.'];
  const sorted = [...days].sort((a, b) => a.day.localeCompare(b.day));
  const first = sorted[0]!.day;
  const last = sorted[sorted.length - 1]!.day;
  const requests = days.reduce((n, d) => n + d.requests, 0);
  const chats = new Map<string, { title: string; turns: number }>();
  for (const d of days) for (const c of d.chats) {
    const key = `${c.project}|${c.session}`;
    const title = c.title || c.turns[c.turns.length - 1]?.request || c.session;
    const old = chats.get(key);
    chats.set(key, { title, turns: (old?.turns ?? 0) + c.turns.length });
  }
  const commits = days.flatMap((d) => d.commits);
  const when = first === last
    ? (nl ? `Op ${longDay(first, lang)}` : `On ${longDay(first, lang)}`)
    : (nl ? `Van ${longDay(first, lang)} tot ${longDay(last, lang)}` : `From ${longDay(first, lang)} to ${longDay(last, lang)}`);
  const top = [...chats.values()].sort((a, b) => b.turns - a.turns).slice(0, 3).map((c) => quote(c.title));
  const out: string[] = [];
  if (chats.size > 0) {
    out.push(nl
      ? `${when} werkte je in ${plural(chats.size, 'chat', 'chats')} (${plural(requests, 'verzoek', 'verzoeken')}), vooral aan ${joinList(top, lang)}.`
      : `${when} you worked in ${plural(chats.size, 'chat', 'chats')} (${plural(requests, 'request', 'requests')}), mostly on ${joinList(top, lang)}.`);
  } else {
    out.push(nl ? `${when} waren er geen chats.` : `${when} there were no chats.`);
  }
  if (commits.length > 0) {
    const latest = [...commits].sort((a, b) => b.atMs - a.atMs).slice(0, 2).map((c) => quote(c.subject));
    out.push(nl
      ? `Er ${commits.length === 1 ? 'kwam' : 'kwamen'} ${plural(commits.length, 'commit', 'commits')} bij, als laatste ${joinList(latest, lang)}.`
      : `${plural(commits.length, 'commit', 'commits')} landed, the latest ${joinList(latest, lang)}.`);
  }
  if (days.length > 1) {
    const busiest = [...days].sort((a, b) => b.requests - a.requests)[0]!;
    if (busiest.requests > 0) {
      out.push(nl
        ? `De drukste dag was ${longDay(busiest.day, lang)}, met ${plural(busiest.requests, 'verzoek', 'verzoeken')}.`
        : `The busiest day was ${longDay(busiest.day, lang)}, with ${plural(busiest.requests, 'request', 'requests')}.`);
    }
  }
  return out;
}

function search(answer: Extract<HistoryAnswer, { kind: 'search' }>, lang: Lang): string[] {
  const nl = lang === 'nl';
  const turns = answer.entries.filter((e) => e.kind !== 'commit');
  const commits = answer.entries.filter((e) => e.kind === 'commit');
  const parts: string[] = [];
  if (turns.length) parts.push(plural(turns.length, nl ? 'agentbeurt' : 'agent turn', nl ? 'agentbeurten' : 'agent turns'));
  if (commits.length) parts.push(plural(commits.length, 'commit', 'commits'));
  if (answer.chats.length) parts.push(plural(answer.chats.length, nl ? 'chatbericht' : 'chat message', nl ? 'chatberichten' : 'chat messages'));
  if (parts.length === 0) return [];
  const out = [nl ? `In de history vond ik ${joinList(parts, lang)}.` : `In the history I found ${joinList(parts, lang)}.`];
  const newest = [...answer.entries].sort((a, b) => b.atMs - a.atMs)[0];
  if (newest) {
    out.push(nl
      ? `Het meest recente is van ${shortDate(newest.atMs, lang)}: ${quote(newest.title)}${newest.outcome ? `, met als uitkomst ${quote(newest.outcome)}` : ''}.`
      : `The most recent is from ${shortDate(newest.atMs, lang)}: ${quote(newest.title)}${newest.outcome ? `, with the outcome ${quote(newest.outcome)}` : ''}.`);
  } else if (answer.chats[0]) {
    out.push(nl ? `Het meest recente: ${quote(answer.chats[0].snippet)}.` : `The most recent: ${quote(answer.chats[0].snippet)}.`);
  }
  return out;
}

function memoryLines(memories: readonly MemoryHit[], lang: Lang): string[] {
  const nl = lang === 'nl';
  const kept = memories.filter((m) => m.kind !== 'turn');
  if (kept.length === 0) return [];
  const names = kept.slice(0, 3).map((m) => quote(m.title));
  const meaning = kept.some((m) => m.byMeaning);
  return [nl
    ? `In het geheugen ${kept.length === 1 ? 'staat' : 'staan'} ${plural(kept.length, 'herinnering', 'herinneringen')} die ${kept.length === 1 ? 'past' : 'passen'}: ${joinList(names, lang)}${meaning ? ', deels gevonden op betekenis' : ''}.`
    : `The memory holds ${plural(kept.length, 'matching memory', 'matching memories')}: ${joinList(names, lang)}${meaning ? ', some found by meaning' : ''}.`];
}

/** "Nothing found for yesterday (Fri 11 Dec)", or for a longer period with its first and last day. */
export function nothingFor(period: { words: string; since: string | null; until: string | null }, lang: Lang): string {
  const locale = lang === 'nl' ? 'nl-NL' : 'en-GB';
  const day = (d: string) => new Date(`${d}T12:00:00`).toLocaleDateString(locale, { weekday: 'short', day: 'numeric', month: 'short' });
  const dates = period.since && period.until
    ? (period.since === period.until ? day(period.since) : `${day(period.since)} – ${day(period.until)}`)
    : period.since ? day(period.since) : '';
  const head = lang === 'nl' ? `Niets gevonden voor ${period.words}` : `Nothing found for ${period.words}`;
  return `${head}${dates ? ` (${dates})` : ''}.`;
}

/** The written answer: a few short paragraphs. */
export function composeAnswer(question: string, history: HistoryAnswer | null, memories: readonly MemoryHit[], period: { words: string; since: string | null; until: string | null } | null = null): string[] {
  const lang = languageOf(question);
  // A period with nothing in it says so, with its dates: "Nothing found for yesterday (Fri 11 Dec)".
  if (history?.kind === 'overview' && history.days.length === 0 && period) return [nothingFor(period, lang)];
  const body = history?.kind === 'overview' ? overview(history.days, lang) : history ? search(history, lang) : [];
  const out = [...body, ...memoryLines(memories, lang)];
  if (out.length === 0) {
    return [lang === 'nl'
      ? `Ik vond niets over ${quote(question)}. Probeer andere woorden, of kies All time.`
      : `I found nothing about ${quote(question)}. Try other words, or choose All time.`];
  }
  return out;
}

/** The first `words` words of the paragraphs, for an answer that appears word by word. */
export function revealed(paragraphs: readonly string[], words: number): { paragraphs: string[]; done: boolean } {
  const out: string[] = [];
  let left = Math.max(0, words);
  for (const p of paragraphs) {
    if (left <= 0) break;
    const parts = p.split(/(\s+)/);
    const count = parts.filter((w) => w.trim() !== '').length;
    if (count <= left) { out.push(p); left -= count; continue; }
    let taken = 0;
    let text = '';
    for (const part of parts) {
      if (part.trim() !== '') { if (taken === left) break; taken++; }
      text += part;
    }
    out.push(text.trimEnd());
    left = 0;
  }
  const total = paragraphs.reduce((n, p) => n + p.split(/\s+/).filter(Boolean).length, 0);
  return { paragraphs: out, done: words >= total };
}
