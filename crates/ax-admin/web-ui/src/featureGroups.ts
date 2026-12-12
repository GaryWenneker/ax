// "kan je dat groeperen qua functionaliteit?", "group it by feature": ax groups a period's
// chats and commits itself, by what they are about, instantly and without the model. The
// area comes from the commit's conventional-commit scope or "Area:" prefix, the branch a
// merge names, a path, or a keyword of the subject or chat title. Nothing is invented: a
// row no rule places goes under "Other". Pure, so it is tested with node.

import type { PeriodRow } from './answerViews.ts';

export type Lang = 'nl' | 'en';

/** Whether a follow-up asks for the work grouped by feature, topic or area. */
export function groupAsk(question: string): boolean {
  const q = question.trim();
  if (/\b(groepe?er(en|d)?|gegroepeerd|groepjes|group(ed|ing)?|categori[sz]e|categoriseer|indelen|deel .{0,20} in)\b/i.test(q)) {
    // "per dag" and "per project" are layouts of their own (followUp.ts).
    return !/\b(per|by|op) (dag|day|datum|date|project|map|folder|repo)\b/i.test(q);
  }
  return /\b(per|by|qua|op) (functionaliteit|functie|feature|features|onderwerp|onderwerpen|topic|topics|thema|theme|area|gebied|onderdeel|onderdelen|component)\b/i.test(q);
}

/** An area of the work, with its name in both languages. */
interface Area { id: string; nl: string; en: string }

const A = (id: string, nl: string, en = nl): Area => ({ id, nl, en });
const AREAS = {
  admin: A('admin', 'AX Admin'),
  history: A('history', 'Historie en zoeken', 'History and search'),
  memory: A('memory', 'Geheugen en vault', 'Memory and vault'),
  model: A('model', 'Antwoordmodel en semantisch zoeken', 'Answer model and semantic search'),
  mcp: A('mcp', 'MCP en server', 'MCP and server'),
  cli: A('cli', 'CLI'),
  preflight: A('preflight', 'Preflight, regels en skills', 'Preflight, rules and skills'),
  index: A('index', 'Index en graaf', 'Index and graph'),
  usage: A('usage', 'Verbruik en tokens', 'Usage and tokens'),
  docs: A('docs', 'Docs en site', 'Docs and site'),
  release: A('release', 'Release en deploy', 'Release and deploy'),
  deps: A('deps', 'Dependencies'),
  tests: A('tests', 'Tests en CI', 'Tests and CI'),
  other: A('other', 'Overig', 'Other'),
} as const;
export type AreaId = keyof typeof AREAS;

/** Paths to areas, most specific first (crates/ax-admin → AX Admin). */
const PATHS: [RegExp, AreaId][] = [
  [/(^|\/)crates\/ax-admin\b|(^|\/)web-ui\//, 'admin'],
  [/(^|\/)crates\/ax-(mcp|server|remote)\b/, 'mcp'],
  [/(^|\/)crates\/ax-cli\b/, 'cli'],
  [/(^|\/)crates\/ax-(memory|vault)\b/, 'memory'],
  [/(^|\/)crates\/ax-neural\b/, 'model'],
  [/(^|\/)crates\/ax-usage\b/, 'usage'],
  [/(^|\/)crates\/ax-(db|graph|index|parse|lsp)\b/, 'index'],
  [/(^|\/)crates\/ax-(core|policy)\b|(^|\/)\.agents\//, 'preflight'],
  [/(^|\/)(site|docs)\//, 'docs'],
  [/(^|\/)\.github\/|(^|\/)tests?\//, 'tests'],
  [/(^|\/)(deploy|templates|release)\//, 'release'],
];

/** The area of a file path; null when no rule knows it. */
export function areaOfPath(path: string): AreaId | null {
  const p = path.replace(/\\/g, '/');
  for (const [re, area] of PATHS) if (re.test(p)) return area;
  return null;
}

/** Words of a subject or title to areas; the word that comes first decides, and on the same
 * spot the earlier rule. */
const WORDS: [RegExp, AreaId][] = [
  [/\b(bump|deps|dependabot|dependency|dependencies)\b/i, 'deps'],
  [/\b(release|version|versie|deploy(ment)?|templates?|pointer|publish|publiceer|publiceren|upgrade)\b|\bv?\d{4}\.\d+\.\d+\b/i, 'release'],
  [/\b(docs?|site|guide|readme|screenshots?|documentatie)\b/i, 'docs'],
  [/\b(memory|memories|geheugen|vault|recall|remember|seeding|engram)\b/i, 'memory'],
  [/\b(model|semantic|semantisch|embed(ding)?s?|neural|qwen|answer model|antwoordmodel)\b/i, 'model'],
  [/\b(history|historie|geschiedenis|period|periode|gisteren|yesterday|search|zoeken|zoek)\b/i, 'history'],
  [/\b(preflight|policy|rules?|regels?|skills?|directive|spec)\b/i, 'preflight'],
  [/\b(usage|tokens?|verbruik|cost|kosten|budget|pricing)\b/i, 'usage'],
  [/\b(ax[- ]admin|admin|web-?ui|ui|page|pagina|button|knop|lijsten|scroll(en)?|layout|css)\b/i, 'admin'],
  [/\b(mcp|server|remote|daemon|oauth|login)\b/i, 'mcp'],
  [/\b(index|indexing|graph|graaf|sync|lsp|lock)\b/i, 'index'],
  [/\b(cli|command|commando|terminal|stdout)\b/i, 'cli'],
  [/\b(tests?|ci|e2e|playwright|validator)\b/i, 'tests'],
];

/** Scopes and "Area:" prefixes to areas ("feat(admin): …", "AX Admin: …", "Docs: …"). */
function areaOfScope(scope: string): AreaId | null {
  const s = scope.trim().toLowerCase();
  if (!s) return null;
  const path = areaOfPath(s.includes('/') ? s : `crates/${s.startsWith('ax-') ? s : `ax-${s}`}`);
  if (path) return path;
  for (const [re, area] of WORDS) if (re.test(s)) return area;
  return null;
}

/**
 * The area of a commit subject or chat title: its conventional-commit scope or prefix
 * first, then the branches a merge names, then its words; null when none fits.
 */
export function areaOf(text: string): AreaId | null {
  const t = text.trim();
  const conventional = /^(\w+)(?:\(([^)]+)\))?!?:\s/.exec(t);
  if (conventional) {
    const byScope = conventional[2] ? areaOfScope(conventional[2]) : null;
    if (byScope) return byScope;
    const type = (conventional[1] ?? '').toLowerCase();
    if (type === 'docs') return 'docs';
    if (type === 'test' || type === 'ci') return 'tests';
    if (type === 'build' || type === 'chore') { const w = wordsArea(t); if (w) return w; }
  }
  const prefix = /^([A-Za-z][\w .()-]{1,24}):\s/.exec(t);
  if (prefix && !conventional) {
    const byPrefix = areaOfScope(prefix[1] ?? '');
    if (byPrefix) return byPrefix;
  }
  // "Merge pull request #557 from owner/release/pointer-v1", "Merge branch 'x' into next/history-admin".
  const merge = /^Merge (?:pull request #\d+ from \S+?\/(\S+)|branch '([^']+)'(?: into (\S+))?)/i.exec(t);
  if (merge) {
    const branches = [merge[1], merge[3], merge[2]].filter((b): b is string => !!b).map((b) => b.replace(/^(next|feature|fix|worktree-agent)[/-]/i, '').replace(/[-_/]/g, ' '));
    for (const b of branches) { const w = wordsArea(b); if (w) return w; }
    return null;
  }
  return wordsArea(t);
}

/** The area whose word comes first in the text ("History by period … project memory" is History). */
function wordsArea(text: string): AreaId | null {
  let best: { at: number; area: AreaId } | null = null;
  for (const [re, area] of WORDS) {
    const m = re.exec(text);
    if (m && (!best || m.index < best.at)) best = { at: m.index, area };
  }
  return best?.area ?? null;
}

export interface FeatureGroup {
  area: AreaId;
  label: string;
  rows: PeriodRow[];
  commits: number;
  chats: number;
}

const rowText = (r: PeriodRow) => (r.kind === 'commit' ? r.subject : `${r.title} ${r.subtitle ?? ''}`);

/**
 * The rows grouped by area, the biggest group first and "Other" last. Rows keep their
 * order (newest first) inside a group. Same rows in, same groups out.
 */
export function featureGroups(rows: readonly PeriodRow[], lang: Lang): FeatureGroup[] {
  const groups = new Map<AreaId, PeriodRow[]>();
  for (const r of rows) {
    const area = areaOf(rowText(r)) ?? 'other';
    groups.set(area, [...(groups.get(area) ?? []), r]);
  }
  const order = Object.keys(AREAS) as AreaId[];
  return [...groups.entries()]
    .map(([area, list]) => ({ area, label: AREAS[area][lang], rows: list, commits: list.filter((r) => r.kind === 'commit').length, chats: list.filter((r) => r.kind === 'chat').length }))
    .sort((a, b) => Number(a.area === 'other') - Number(b.area === 'other') || b.rows.length - a.rows.length || order.indexOf(a.area) - order.indexOf(b.area));
}

const clip = (s: string, n = 100) => { const one = s.replace(/\s+/g, ' ').trim(); return one.length > n ? `${one.slice(0, n - 1)}…` : one; };

/**
 * The groups as Markdown: per area a heading with its counts and its rows (at most
 * `perGroup`, then "and N more"). Merge commits stay out of the list when the group has
 * other work; they are counted.
 */
export function groupsAnswer(rows: readonly PeriodRow[], lang: Lang, perGroup = 6): string {
  const nl = lang === 'nl';
  const groups = featureGroups(rows, lang);
  if (groups.length === 0) return nl ? 'Er is niets om te groeperen in deze periode.' : 'There is nothing to group in this period.';
  const count = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;
  const out: string[] = [nl
    ? `Het werk van deze periode in ${count(groups.length, 'groep', 'groepen')}, door ax ingedeeld op onderwerp:`
    : `The work of this period in ${count(groups.length, 'group', 'groups')}, grouped by ax by topic:`, ''];
  for (const g of groups) {
    const parts = [g.chats ? count(g.chats, 'chat', 'chats') : '', g.commits ? count(g.commits, 'commit', 'commits') : ''].filter(Boolean).join(', ');
    out.push(`**${g.label}** (${parts})`);
    const isMerge = (r: PeriodRow) => r.kind === 'commit' && /^Merge (pull request|branch)\b/i.test(r.subject);
    const shown = g.rows.some((r) => !isMerge(r)) ? g.rows.filter((r) => !isMerge(r)) : g.rows;
    for (const r of shown.slice(0, perGroup)) out.push(`- ${r.kind === 'commit' ? `\`${r.hash.slice(0, 7)}\` ${clip(r.subject)}` : `chat: ${clip(r.title)}`}`);
    const more = g.rows.length - Math.min(perGroup, shown.length);
    if (more > 0) out.push(nl ? `- … en ${more} meer` : `- … and ${more} more`);
    out.push('');
  }
  return out.join('\n').trim();
}

/**
 * The groups as a Markdown table ("gegroepeerd … in een tabel"): per area its counts and a few
 * examples, merge commits left out of the examples when the area has other work.
 */
export function groupsTable(rows: readonly PeriodRow[], lang: Lang, examples = 3): string {
  const nl = lang === 'nl';
  const groups = featureGroups(rows, lang);
  if (groups.length === 0) return nl ? 'Er is niets om te groeperen in deze periode.' : 'There is nothing to group in this period.';
  const cell = (s: string) => s.replace(/\\/g, '\\\\').replace(/\|/g, '\\|');
  const isMerge = (r: PeriodRow) => r.kind === 'commit' && /^Merge (pull request|branch)\b/i.test(r.subject);
  const out = [
    nl ? `Het werk van deze periode in ${groups.length} ${groups.length === 1 ? 'groep' : 'groepen'}, door ax ingedeeld op onderwerp:` : `The work of this period in ${groups.length} ${groups.length === 1 ? 'group' : 'groups'}, grouped by ax by topic:`,
    '',
    nl ? '| Onderwerp | Commits | Chats | Voorbeelden |' : '| Area | Commits | Chats | Examples |',
    '| --- | ---: | ---: | --- |',
  ];
  for (const g of groups) {
    const pick = g.rows.some((r) => !isMerge(r)) ? g.rows.filter((r) => !isMerge(r)) : g.rows;
    const ex = pick.slice(0, examples).map((r) => cell(clip(r.kind === 'commit' ? r.subject : r.title, 60))).join('; ');
    out.push(`| ${cell(g.label)} | ${g.commits} | ${g.chats} | ${ex} |`);
  }
  return out.join('\n');
}
