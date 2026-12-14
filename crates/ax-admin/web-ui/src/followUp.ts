// Follow-ups that ask ax to lay out what it already found ("zet het in een tabel",
// "as a list per day", "only the commits"): ax answers them itself from the data of
// the chat's period, without the model. Pure, so it is tested with node.

import { commitUrl, refSegments, remoteToWeb, shortSha } from './refLinks.ts';
import type { HistoryAnswer, HistoryChat, HistoryDay } from './historyModel.ts';

export type Lang = 'nl' | 'en';

export interface LayoutAsk {
  shape: 'table' | 'list';
  /** Only commits, only chats, or both. */
  only: 'commits' | 'chats' | null;
  /** Grouped per day or per project/folder. */
  group: 'day' | 'project' | null;
  /** Oldest first instead of newest first. */
  oldestFirst: boolean;
}

const TABLE = /\b(tabel|table|tabelvorm|kolommen|columns)\b/i;
const LIST = /\b(lijst(je)?|list|boom|boomstructuur|tree|opsomming|opsommen|bullets?|punten|uitschrijven|overzicht|overview|samenvatting)\b/i;
const SORT = /\b(sorteer|sorteren|sort(ed)?|order(ed)?|volgorde|chronologisch|chronological)\b/i;
const PER_DAY = /\b(per dag|by day|per day|each day|elke dag)\b/i;
const PER_PROJECT = /\b(per (project|map|folder|repo|repository)|by (project|folder|repo|repository))\b/i;
const ONLY_COMMITS = /\b(alleen|enkel|only|just)\b.{0,20}\bcommits?\b|\bcommits only\b/i;
const ONLY_CHATS = /\b(alleen|enkel|only|just)\b.{0,20}\b(chats?|sessies|sessions|gesprekken)\b/i;
const OLDEST = /\b(oudste eerst|oldest first|chronologisch|chronological|van oud naar nieuw)\b/i;

/** Whether a follow-up asks for the earlier answer in another layout, and which. */
export function layoutAsk(question: string): LayoutAsk | null {
  const q = question.trim();
  const table = TABLE.test(q);
  const list = LIST.test(q);
  const sort = SORT.test(q);
  const day = PER_DAY.test(q);
  const project = PER_PROJECT.test(q);
  const commits = ONLY_COMMITS.test(q);
  const chats = ONLY_CHATS.test(q);
  if (!table && !list && !sort && !day && !project && !commits && !chats) return null;
  return {
    shape: table ? 'table' : 'list',
    only: commits ? 'commits' : chats ? 'chats' : null,
    group: day ? 'day' : project ? 'project' : null,
    oldestFirst: OLDEST.test(q),
  };
}

const folderName = (path: string | null) => (path ? path.replace(/\/+$/, '').split('/').pop() || path : '');
const cell = (s: string) => s.replace(/\\/g, '\\\\').replace(/\|/g, '\\|').replace(/\s+/g, ' ').trim();
const clip = (s: string, n = 90) => (s.length > n ? `${s.slice(0, n - 1)}…` : s);

function chatTitle(c: HistoryChat): string {
  const first = [...c.turns].sort((a, b) => a.atMs - b.atMs)[0];
  return clip(c.title || first?.request || c.session);
}

interface Row { atMs: number; day: string; kind: 'commit' | 'chat'; what: string; where: string; detail: string }

function hashCell(hash: string, remote: string | null | undefined): string {
  const url = commitUrl(remoteToWeb(remote ?? null), hash);
  return url ? `[${shortSha(hash)}](${url})` : `\`${shortSha(hash)}\``;
}

/** A subject with its pull requests and work items as Markdown links. */
function linkedSubject(subject: string, remote: string | null | undefined): string {
  const repo = remoteToWeb(remote ?? null);
  return refSegments(cell(clip(subject, 110)), repo).map((s) => (s.ref?.url ? `[${s.text}](${s.ref.url})` : s.text)).join('');
}

function rowsOf(days: readonly HistoryDay[], ask: LayoutAsk, lang: Lang): Row[] {
  const nl = lang === 'nl';
  const rows: Row[] = [];
  for (const d of days) {
    if (ask.only !== 'chats') {
      for (const c of d.commits) rows.push({ atMs: c.atMs, day: d.day, kind: 'commit', what: linkedSubject(c.subject, c.remote), where: cell(folderName(c.folder)), detail: hashCell(c.hash, c.remote) });
    }
    if (ask.only !== 'commits') {
      for (const c of d.chats) {
        const at = Math.max(0, ...c.turns.map((t) => t.atMs));
        const n = c.turns.length;
        rows.push({ atMs: at, day: d.day, kind: 'chat', what: cell(chatTitle(c)), where: cell(folderName(c.sourceDir ?? c.project)), detail: nl ? `${n} ${n === 1 ? 'verzoek' : 'verzoeken'}${c.agent ? ` · ${c.agent}` : ''}` : `${n} ${n === 1 ? 'request' : 'requests'}${c.agent ? ` · ${c.agent}` : ''}` });
      }
    }
  }
  rows.sort((a, b) => (ask.oldestFirst ? a.atMs - b.atMs : b.atMs - a.atMs));
  return rows;
}

/**
 * The earlier answer of a period in the layout the follow-up asked for, as
 * Markdown: a table (when, what, where, hash or requests) or a list, newest
 * first unless asked otherwise, grouped per day or project when asked. Commit
 * hashes and "(#42)" link to the forge when the remote is known.
 */
export function layoutAnswer(answer: HistoryAnswer | null, ask: LayoutAsk, lang: Lang, time: (ms: number) => string, dayName: (day: string) => string): string | null {
  if (!answer || answer.kind !== 'overview') return null;
  const nl = lang === 'nl';
  const rows = rowsOf(answer.days, ask, lang);
  if (rows.length === 0) return nl ? 'Er is niets om op een rij te zetten in deze periode.' : 'There is nothing to lay out in this period.';
  const kind = (r: Row) => (r.kind === 'commit' ? 'commit' : 'chat');
  const groups = new Map<string, Row[]>();
  for (const r of rows) {
    const key = ask.group === 'project' ? (r.where || (nl ? '(geen map)' : '(no folder)')) : ask.group === 'day' ? r.day : '';
    groups.set(key, [...(groups.get(key) ?? []), r]);
  }
  const out: string[] = [];
  for (const [key, list] of groups) {
    if (key) out.push(`**${ask.group === 'day' ? dayName(key) : key}**`, '');
    if (ask.shape === 'table') {
      const head = nl ? ['Wanneer', 'Wat', 'Soort', 'Map', 'Details'] : ['When', 'What', 'Kind', 'Folder', 'Details'];
      out.push(`| ${head.join(' | ')} |`, `| ${head.map(() => '---').join(' | ')} |`);
      for (const r of list) out.push(`| ${ask.group === 'day' ? time(r.atMs) : `${dayName(r.day)} ${time(r.atMs)}`} | ${r.what} | ${kind(r)} | ${r.where} | ${r.detail} |`);
    } else {
      for (const r of list) out.push(`- ${ask.group === 'day' ? time(r.atMs) : `${dayName(r.day)} ${time(r.atMs)}`} · ${r.kind === 'commit' ? `${r.detail} ` : ''}${r.what}${r.where ? ` (${r.where})` : ''}${r.kind === 'chat' ? ` · ${r.detail}` : ''}`);
    }
    out.push('');
  }
  return out.join('\n').trim();
}

const CORRECTION = /\b(klopt niet|niet waar|dat is fout|onjuist|that'?s (not right|wrong)|not true|that is wrong|wrong)\b/i;
const WEEKDAY = /\b(maandag|dinsdag|woensdag|donderdag|vrijdag|zaterdag|zondag|monday|tuesday|wednesday|thursday|friday|saturday|sunday|vandaag|today)\b/i;

/**
 * A correction about the date ("dat klopt niet. het is zaterdag."): ax answers it from the
 * clock, never from the model, saying what today is and which period the chat was about.
 * `period` is that period in words with its dates, such as "gisteren (vrijdag 11 december)".
 */
export function correctionAnswer(question: string, now: number, period: string | null, lang: Lang, locale: string): string | null {
  if (!CORRECTION.test(question) || !WEEKDAY.test(question)) return null;
  const day = (ms: number) => new Date(ms).toLocaleDateString(lang === 'nl' ? 'nl-NL' : locale, { weekday: 'long', day: 'numeric', month: 'long' });
  const today = day(now);
  const yesterday = day(now - 86_400_000);
  if (lang === 'nl') return `Klopt, vandaag is ${today}; gisteren was ${yesterday}.${period ? ` Het overzicht hierboven ging over ${period}.` : ''}`;
  return `Right, today is ${today}; yesterday was ${yesterday}.${period ? ` The overview above was about ${period}.` : ''}`;
}
