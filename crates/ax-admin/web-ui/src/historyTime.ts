// Questions about a period and about time spent, answered from timestamps, never
// guessed: the period a question names (it wins over the selected chip), and the
// active time of the chats in it. Pure, so it is tested with node.

import { PERIODS, dayOf, periodEnd, periodStart, type HistoryChat, type HistoryDay, type Period } from './historyModel.ts';

const PERIOD_PATTERNS: readonly (readonly [RegExp, Period])[] = [
  [/\b(eergisteren)\b/i, 'custom'],
  [/\b(gisteren|yesterday)\b/i, 'yesterday'],
  [/\b(vandaag|today|vanochtend|vanmiddag|this morning|this afternoon)\b/i, 'today'],
  [/\b(vorige|afgelopen) week\b|\blast week\b|\bpast week\b/i, 'last week'],
  [/\bdeze week\b|\bthis week\b/i, 'this week'],
  [/\b(vorige|afgelopen) maand\b|\blast month\b|\bpast month\b/i, 'last month'],
  [/\bdeze maand\b|\bthis month\b/i, 'this month'],
  [/\b(afgelopen|laatste) 30 dagen\b|\b(last|past) 30 days\b/i, 'last 30 days'],
  [/\b(in het verleden|ooit|altijd al|all time|ever|in the past)\b/i, 'all'],
];

/** The period a question names, which wins over the chip; null when it names none. "Eergisteren" is the day before yesterday. */
export function periodInQuestion(text: string): { period: Period; dayBeforeYesterday: boolean } | null {
  for (const [re, period] of PERIOD_PATTERNS) {
    if (re.test(text)) return { period, dayBeforeYesterday: period === 'custom' };
  }
  return null;
}

/** The days a question's own period covers; null when it names none. "All time" has no bounds. */
export function questionBounds(text: string, now: number): { period: Period; label: string; since: string | null; until: string | null } | null {
  const named = periodInQuestion(text);
  if (!named) return null;
  if (named.dayBeforeYesterday) {
    const d = new Date(now);
    const day = dayOf(new Date(d.getFullYear(), d.getMonth(), d.getDate() - 2, 12).getTime());
    return { period: 'custom', label: 'The day before yesterday', since: day, until: day };
  }
  if (named.period === 'all') return { period: 'all', label: 'All time', since: null, until: null };
  return { period: named.period, label: periodLabel(named.period), since: periodStart(named.period, now, ''), until: periodEnd(named.period, now, '') };
}

/** The label of a period, as the chips show it. */
export function periodLabel(p: Period): string {
  const labels: Record<Period, string> = {
    all: 'All time', today: 'Today', yesterday: 'Yesterday', 'this week': 'This week', 'last week': 'Last week',
    'last 30 days': 'Last 30 days', 'this month': 'This month', 'last month': 'Last month', custom: 'Dates',
  };
  return labels[p];
}

export const isPeriod = (p: string): p is Period => (PERIODS as readonly string[]).includes(p);

const TIME_QUESTION = /\b(hoeveel tijd|hoe lang|hoeveel uur|hoeveel uren|tijd (besteed|benut|gestoken|gewerkt)|bezig geweest|how much time|how long|how many hours|time spent|spent (on|time)|worked (on|for))\b/i;

/** The question asks how much time something took. */
export function isTimeQuestion(text: string): boolean {
  return TIME_QUESTION.test(text);
}

/** A gap between two requests of one chat up to this long counts as working time. */
export const ACTIVE_GAP_MS = 15 * 60_000;
/** A request on its own counts for this long. */
export const MIN_EVENT_MS = 2 * 60_000;

type Span = [number, number];

/** Spans of activity from a chat's request times: consecutive requests closer than `gap` join. */
export function activeSpans(times: readonly number[], gap = ACTIVE_GAP_MS, min = MIN_EVENT_MS): Span[] {
  const sorted = [...times].filter((t) => t > 0).sort((a, b) => a - b);
  const spans: Span[] = [];
  for (const t of sorted) {
    const last = spans[spans.length - 1];
    if (last && t - last[1] <= gap) last[1] = Math.max(last[1], t + min);
    else spans.push([t, t + min]);
  }
  return spans;
}

/** Spans joined where they overlap. */
export function mergeSpans(spans: readonly Span[]): Span[] {
  const sorted = [...spans].sort((a, b) => a[0] - b[0]);
  const out: Span[] = [];
  for (const [a, b] of sorted) {
    const last = out[out.length - 1];
    if (last && a <= last[1]) last[1] = Math.max(last[1], b);
    else out.push([a, b]);
  }
  return out;
}

const total = (spans: readonly Span[]) => spans.reduce((n, [a, b]) => n + (b - a), 0);

export interface ChatTime {
  chat: HistoryChat;
  ms: number;
  requests: number;
  firstMs: number;
  lastMs: number;
}

export interface TimeSpent {
  /** Active time over all chats, overlap counted once. */
  totalMs: number;
  /** Per chat, longest first. */
  chats: ChatTime[];
  /** Per agent, overlap within the agent counted once, longest first. */
  agents: { agent: string; ms: number }[];
  requests: number;
  commits: number;
  firstMs: number | null;
  lastMs: number | null;
}

/**
 * Active time in the days of an overview: per chat, the requests closer than 15
 * minutes apart join into spans (a lone request counts 2 minutes); the total
 * merges the spans of all chats, so parallel chats are not counted twice.
 */
export function timeSpent(days: readonly HistoryDay[]): TimeSpent {
  const byChat = new Map<string, { chat: HistoryChat; times: number[] }>();
  let commits = 0;
  for (const d of days) {
    commits += d.commits.length;
    for (const c of d.chats) {
      const key = `${c.project}|${c.session}`;
      const old = byChat.get(key);
      if (old) old.times.push(...c.turns.map((t) => t.atMs));
      else byChat.set(key, { chat: c, times: c.turns.map((t) => t.atMs) });
    }
  }
  const all: Span[] = [];
  const perAgent = new Map<string, Span[]>();
  const chats: ChatTime[] = [];
  for (const { chat, times } of byChat.values()) {
    const spans = activeSpans(times);
    if (spans.length === 0) continue;
    all.push(...spans);
    const agent = chat.agent || 'unknown agent';
    perAgent.set(agent, [...(perAgent.get(agent) ?? []), ...spans]);
    const valid = times.filter((t) => t > 0);
    chats.push({ chat, ms: total(spans), requests: valid.length, firstMs: Math.min(...valid), lastMs: Math.max(...valid) });
  }
  chats.sort((a, b) => b.ms - a.ms);
  const agents = [...perAgent.entries()].map(([agent, spans]) => ({ agent, ms: total(mergeSpans(spans)) })).sort((a, b) => b.ms - a.ms);
  const merged = mergeSpans(all);
  return {
    totalMs: total(merged), chats, agents,
    requests: chats.reduce((n, c) => n + c.requests, 0), commits,
    firstMs: merged[0]?.[0] ?? null, lastMs: merged.length ? merged[merged.length - 1]![1] : null,
  };
}

/** "3 h 25 min", "45 min", "3 u 25 min" in Dutch. */
export function duration(ms: number, lang: 'nl' | 'en' = 'en'): string {
  const mins = Math.round(ms / 60_000);
  const h = Math.floor(mins / 60);
  const m = mins % 60;
  const hour = lang === 'nl' ? 'u' : 'h';
  if (h === 0) return `${m} min`;
  return m === 0 ? `${h} ${hour}` : `${h} ${hour} ${m} min`;
}

/** The sentence that answers a time question, with how it was worked out. */
export function timeAnswer(t: TimeSpent, periodName: string, lang: 'nl' | 'en'): { headline: string; method: string } {
  if (t.chats.length === 0) {
    return lang === 'nl'
      ? { headline: `Ik vond ${periodName.toLowerCase()} geen chats, dus ook geen bestede tijd.`, method: '' }
      : { headline: `I found no chats ${periodName.toLowerCase()}, so no time spent.`, method: '' };
  }
  const n = t.chats.length;
  return lang === 'nl'
    ? {
      headline: `${periodName} was er ongeveer ${duration(t.totalMs, 'nl')} actieve tijd, verdeeld over ${n} ${n === 1 ? 'chat' : 'chats'} met ${t.requests} ${t.requests === 1 ? 'verzoek' : 'verzoeken'}${t.commits ? ` en ${t.commits} ${t.commits === 1 ? 'commit' : 'commits'}` : ''}.`,
      method: 'Berekend uit de tijden van de verzoeken: per chat telt de tijd tussen verzoeken die minder dan 15 minuten uit elkaar liggen, een los verzoek telt 2 minuten, en tijd waarin chats tegelijk liepen telt één keer.',
    }
    : {
      headline: `${periodName} there was about ${duration(t.totalMs)} of active time, over ${n} ${n === 1 ? 'chat' : 'chats'} with ${t.requests} ${t.requests === 1 ? 'request' : 'requests'}${t.commits ? ` and ${t.commits} ${t.commits === 1 ? 'commit' : 'commits'}` : ''}.`,
      method: 'Worked out from the request times: per chat, the time between requests less than 15 minutes apart counts, a lone request counts 2 minutes, and time when chats ran side by side counts once.',
    };
}

const NL_PERIOD: Record<string, string> = {
  'All time': 'In totaal', Today: 'Vandaag', Yesterday: 'Gisteren', 'This week': 'Deze week', 'Last week': 'Vorige week',
  'Last 30 days': 'De afgelopen 30 dagen', 'This month': 'Deze maand', 'Last month': 'Vorige maand', Dates: 'In die periode',
  'The day before yesterday': 'Eergisteren',
};

/** A period's label as the first words of a sentence in the answer's language. */
export function periodWords(label: string, lang: 'nl' | 'en'): string {
  if (lang === 'nl') return NL_PERIOD[label] ?? label;
  return label === 'All time' ? 'In all history' : label === 'Dates' ? 'In that period' : label;
}
