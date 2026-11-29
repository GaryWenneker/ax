// `[[links]]` between rules and skills, as ax-admin shows and writes them.
// Parsing and resolving follow `ax_policy::links` on the server.

export type LinkKind = 'rule' | 'skill';

/** Something a link can point to: a rule or skill from the lists. */
export interface LinkTarget { kind: LinkKind; id: string; scope: string }

export interface WikiLink {
  /** The exact source text, e.g. `[[pr#Steps|the PR skill]]`. */
  text: string;
  target: string;
  heading: string | null;
  label: string | null;
}

export type LinkSegment = { kind: 'text'; text: string } | { kind: 'link'; link: WikiLink };

/** The inside of `[[…]]` as a link, or null: no nested `[[`, a non-empty target. */
function wikiLink(text: string, inner: string): WikiLink | null {
  if (inner.includes('[[')) return null;
  const bar = inner.indexOf('|');
  const dest = bar < 0 ? inner : inner.slice(0, bar);
  const label = bar < 0 ? '' : inner.slice(bar + 1).trim();
  const hash = dest.indexOf('#');
  const target = (hash < 0 ? dest : dest.slice(0, hash)).trim();
  const heading = hash < 0 ? '' : dest.slice(hash + 1).trim();
  if (!target) return null;
  return { text, target, heading: heading || null, label: label || null };
}

/** One line as text and links. With `skipCode`, inline code spans stay text. */
function scanLine(line: string, skipCode: boolean): LinkSegment[] {
  const out: LinkSegment[] = [];
  let from = 0;
  let i = 0;
  while (i < line.length) {
    if (skipCode && line[i] === '`') {
      let run = 1;
      while (line[i + run] === '`') run += 1;
      const close = line.indexOf('`'.repeat(run), i + run);
      i = close < 0 ? i + run : close + run;
      continue;
    }
    if (line.startsWith('[[', i)) {
      const end = line.indexOf(']]', i + 2);
      const lineEnd = line.indexOf('\n', i);
      // A link closes on the line it opens on.
      if (end >= 0 && (lineEnd < 0 || end < lineEnd)) {
        const link = wikiLink(line.slice(i, end + 2), line.slice(i + 2, end));
        if (link) {
          if (i > from) out.push({ kind: 'text', text: line.slice(from, i) });
          out.push({ kind: 'link', link });
          from = end + 2;
        }
        i = end + 2;
        continue;
      }
    }
    i += 1;
  }
  if (from < line.length) out.push({ kind: 'text', text: line.slice(from) });
  return out;
}

/**
 * Text as text and `[[link]]` segments. With `skipCode`, inline code spans in
 * it stay text; leave it off when the code has been taken out already.
 */
export function splitWikiLinks(text: string, skipCode = false): LinkSegment[] {
  return scanLine(text, skipCode);
}

/**
 * The fence a line opens or closes: its character and length, or null. A
 * backtick after a run of backticks makes the line prose that starts with a
 * code span (as in CommonMark), so the page, the "linked" marks and the writer
 * all read the same lines as text.
 */
export function fenceMarker(line: string): { char: string; length: number } | null {
  const t = line.trimStart();
  const char = t[0];
  if (char !== '`' && char !== '~') return null;
  let length = 1;
  while (t[length] === char) length += 1;
  if (length < 3) return null;
  if (char === '`' && t.includes('`', length)) return null;
  return { char, length };
}

/** Calls `visit` for every line outside fenced code blocks. */
function eachProseLine(body: string, visit: (line: string, index: number) => void): void {
  let fence: { char: string; length: number } | null = null;
  body.split('\n').forEach((line, index) => {
    const marker = fenceMarker(line);
    if (marker) {
      if (!fence) fence = marker;
      else if (marker.char === fence.char && marker.length >= fence.length) fence = null;
      return;
    }
    if (!fence) visit(line, index);
  });
}

/** Every `[[link]]` in a rule or skill text, skipping fenced and inline code. */
export function linksIn(body: string): WikiLink[] {
  const out: WikiLink[] = [];
  eachProseLine(body, (line) => {
    for (const segment of scanLine(line, true)) if (segment.kind === 'link') out.push(segment.link);
  });
  return out;
}

/** The scopes the server keeps in the `global/` folders; every other scope is a project folder. */
const isGlobal = (item: LinkTarget): boolean => item.scope === 'company' || item.scope === 'global' || item.scope === 'private_user';

/** Longest prefix first, so `global/rules/` is not read as a project folder. */
const FOLDERS: readonly { prefix: string; kind: LinkKind; global: boolean }[] = [
  { prefix: 'global/rules/', kind: 'rule', global: true },
  { prefix: 'global/skills/', kind: 'skill', global: true },
  { prefix: 'rules/', kind: 'rule', global: false },
  { prefix: 'skills/', kind: 'skill', global: false },
];

/** A bare name: project rule, skill from another scope, project skill, other rule. */
function bareRank(item: LinkTarget): number {
  if (item.kind === 'rule') return isGlobal(item) ? 4 : 0;
  return isGlobal(item) ? 1 : 2;
}

/** The rule or skill `target` points to, or null when it points to nothing shown here. */
export function resolveLink<T extends LinkTarget>(target: string, items: readonly T[]): T | null {
  let t = target.trim().toLowerCase();
  if (t.endsWith('.md')) t = t.slice(0, -3);
  if (!t) return null;
  for (const folder of FOLDERS) {
    if (!t.startsWith(folder.prefix)) continue;
    const page = t.slice(folder.prefix.length);
    return items.find((item) => item.kind === folder.kind && isGlobal(item) === folder.global && item.id.toLowerCase() === page) ?? null;
  }
  // Any other folder, such as `memories/`, matches nothing: a name never holds a slash.
  let best: T | null = null;
  for (const item of items) {
    if (item.id.toLowerCase() === t && (!best || bareRank(item) < bareRank(best))) best = item;
  }
  return best;
}

/** What a link shows: its label, or the name without folder and `.md`, plus the heading. */
export function linkLabel(link: WikiLink): string {
  if (link.label) return link.label;
  const name = link.target.replace(/\.md$/i, '').split('/').pop() ?? link.target;
  return link.heading ? `${name} › ${link.heading}` : name;
}

/** The text to put inside `[[…]]` so it resolves to `item`: the bare name when that is unambiguous. */
export function linkTargetFor(item: LinkTarget, items: readonly LinkTarget[]): string {
  const bare = resolveLink(item.id, items);
  if (bare && bare.kind === item.kind && bare.scope === item.scope) return item.id;
  return `${isGlobal(item) ? 'global/' : ''}${item.kind === 'rule' ? 'rules' : 'skills'}/${item.id}`;
}

const RELATED = /^#{1,6}\s+related\s*$/i;
const HEADING = /^#{1,6}\s/;

/** The text with `- [[target]]` as the last bullet under `## Related`, adding the section when missing. */
export function addRelated(body: string, target: string): string {
  const bullet = `- [[${target}]]`;
  const lines = body.split('\n');
  let start = -1;
  let end = lines.length;
  eachProseLine(body, (line, index) => {
    if (start < 0) {
      if (RELATED.test(line)) start = index;
    } else if (index < end && HEADING.test(line)) end = index;
  });
  if (start < 0) {
    const text = body.replace(/\s+$/, '');
    return `${text ? `${text}\n\n` : ''}## Related\n\n${bullet}\n`;
  }
  // The last line with text in the section, code blocks included.
  let last = end - 1;
  while (last > start && (lines[last] ?? '').trim() === '') last -= 1;
  if (last === start) lines.splice(start + 1, end - start - 1, '', bullet, '');
  else lines.splice(last + 1, 0, bullet);
  return lines.join('\n');
}

/** Whether the text already links to `item`. */
export function linksTo(body: string, item: LinkTarget, items: readonly LinkTarget[]): boolean {
  return linksIn(body).some((link) => {
    const found = resolveLink(link.target, items);
    return found !== null && found.kind === item.kind && found.id === item.id && found.scope === item.scope;
  });
}

// ---------- Linking two items ----------

/** `ax_policy_manage`, already bound to a connection; rejects when the server refuses. */
export type Manage = (args: Record<string, unknown>) => Promise<{ structuredContent: unknown }>;

export type RelateOutcome =
  /** Both items now link to each other. */
  | { kind: 'both' }
  /** Only `from` links; `to` cannot be changed from here (another scope, or a configured policy root). */
  | { kind: 'one' }
  /** `from` links, but changing `to` failed. */
  | { kind: 'half'; error: string };

interface ManagedDoc { frontmatter: Record<string, unknown>; body: string }

async function loadDoc(manage: Manage, item: LinkTarget): Promise<ManagedDoc> {
  const result = await manage({ action: 'get', kind: item.kind, id: item.id });
  const got = (result.structuredContent ?? {}) as { item?: { frontmatter?: unknown; body?: unknown } };
  const frontmatter = got.item?.frontmatter;
  const body = got.item?.body;
  if (!frontmatter || typeof frontmatter !== 'object' || Array.isArray(frontmatter) || typeof body !== 'string') {
    throw new Error(`The server did not return the ${item.kind} ${item.id}`);
  }
  return { frontmatter: frontmatter as Record<string, unknown>, body };
}

/** A project item in a configured policy root: the server refuses to change it. */
function inPolicyRoot(doc: ManagedDoc): boolean {
  const root = doc.frontmatter.rootId ?? doc.frontmatter.root_id;
  return typeof root === 'string' && root !== '';
}

/** The saved text of the item a link starts from, and whether the server will refuse to change it. */
export async function loadSource(manage: Manage, item: LinkTarget): Promise<{ body: string; locked: boolean }> {
  const doc = await loadDoc(manage, item);
  return { body: doc.body, locked: inPolicyRoot(doc) };
}

/**
 * Adds a link to `to` in the text of `from`, unless it is there. The frontmatter
 * goes back unchanged. With `skipLocked`, an item the server will not change is
 * left alone and false comes back.
 */
async function addLink(manage: Manage, from: LinkTarget, to: LinkTarget, items: readonly LinkTarget[], skipLocked = false): Promise<boolean> {
  const doc = await loadDoc(manage, from);
  if (linksTo(doc.body, to, items)) return true;
  if (skipLocked && inPolicyRoot(doc)) return false;
  const body = addRelated(doc.body, linkTargetFor(to, items));
  await manage({ action: 'save', kind: from.kind, item: { frontmatter: doc.frontmatter, body } });
  return true;
}

/**
 * Links `from` to `to` and, when `to` is a project item, back again. Rejects
 * when `from` could not be changed; nothing is changed then.
 */
export async function relateItems(manage: Manage, from: LinkTarget, to: LinkTarget, items: readonly LinkTarget[]): Promise<RelateOutcome> {
  await addLink(manage, from, to, items);
  if (to.scope !== 'project') return { kind: 'one' };
  try {
    if (!(await addLink(manage, to, from, items, true))) return { kind: 'one' };
  } catch (e) {
    return { kind: 'half', error: e instanceof Error ? e.message : 'The change was refused' };
  }
  return { kind: 'both' };
}

// One link at a time for the whole application: each is a read and a write of
// whole texts, and two at once (from either page) could undo each other.
interface Turn { started: Promise<void>; done: Promise<unknown> }
let lastTurn: Turn = { started: Promise.resolve(), done: Promise.resolve() };

/**
 * Runs `task` after every earlier one has finished, whether it succeeded or
 * not. One that never answers holds the next back for `waitMs` at most,
 * counted from the moment that one started.
 */
export function inTurn<T>(task: () => Promise<T>, waitMs = 30_000): Promise<T> {
  const before = lastTurn;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const limit = before.started.then(() => new Promise<void>((resolve) => { timer = setTimeout(resolve, waitMs); }));
  let begin = (): void => {};
  const started = new Promise<void>((resolve) => { begin = resolve; });
  const run = Promise.race([before.done, limit]).then(() => {
    clearTimeout(timer);
    begin();
    return task();
  });
  lastTurn = { started, done: run.catch(() => undefined) };
  return run;
}
