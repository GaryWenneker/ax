/**
 * A unified diff as rows with old and new line numbers, like GitHub's gutter: the
 * numbers come from the `@@ -a,b +c,d @@` hunk headers. An added line has only a
 * new number, a removed line only an old one, a context line both.
 */

export type DiffRow =
  /** `diff --git a/x b/y`: the start of a file; `from` is set when the file was renamed. */
  | { kind: 'file'; text: string; path: string; from?: string }
  /** index, mode, `---`/`+++`, `rename from`, `similarity index`, `Binary files …`. */
  | { kind: 'meta'; text: string }
  /** `@@ -a,b +c,d @@ context`: a separator with the function it is in. */
  | { kind: 'hunk'; text: string; oldStart: number; newStart: number; context: string }
  | { kind: 'add'; text: string; new: number }
  | { kind: 'del'; text: string; old: number }
  | { kind: 'ctx'; text: string; old: number; new: number }
  /** `\ No newline at end of file`: belongs to the line above it, has no number. */
  | { kind: 'nonl'; text: string };

const HUNK = /^@@@? -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@@?(.*)$/;

function unquote(path: string): string {
  const p = path.trim();
  return p.startsWith('"') && p.endsWith('"') ? p.slice(1, -1) : p;
}

function stripPrefix(path: string): string {
  return unquote(path).replace(/^[ab]\//, '');
}

/** The paths of a `diff --git a/x b/y` line; with spaces in names the split is at ` b/`. */
function gitPaths(line: string): { from: string; to: string } {
  const rest = line.slice('diff --git '.length);
  const at = rest.indexOf(' b/');
  if (at > 0) return { from: stripPrefix(rest.slice(0, at)), to: stripPrefix(rest.slice(at + 1)) };
  const [from = '', to = from] = rest.split(' ');
  return { from: stripPrefix(from), to: stripPrefix(to) };
}

/**
 * Rows of a unified diff (git or plain `diff -u`). Text that is outside a hunk and is
 * no header is kept as `meta`, so nothing of the input is lost.
 */
export function parseDiff(text: string): DiffRow[] {
  const lines = text.replace(/\r\n/g, '\n').split('\n');
  if (lines.length > 1 && lines[lines.length - 1] === '') lines.pop();
  const rows: DiffRow[] = [];
  let file: Extract<DiffRow, { kind: 'file' }> | null = null;
  let oldNo = 0;
  let newNo = 0;
  // Lines still expected in the hunk; outside a hunk both are zero.
  let oldLeft = 0;
  let newLeft = 0;
  for (const line of lines) {
    const inHunk = oldLeft > 0 || newLeft > 0;
    if (inHunk && (line.startsWith('+') || line.startsWith('-') || line.startsWith(' ') || line === '')) {
      if (line.startsWith('+')) {
        rows.push({ kind: 'add', text: line.slice(1), new: newNo++ });
        newLeft--;
      } else if (line.startsWith('-')) {
        rows.push({ kind: 'del', text: line.slice(1), old: oldNo++ });
        oldLeft--;
      } else {
        rows.push({ kind: 'ctx', text: line.slice(1), old: oldNo++, new: newNo++ });
        oldLeft--;
        newLeft--;
      }
      continue;
    }
    if (line.startsWith('\\')) {
      rows.push({ kind: 'nonl', text: line });
      continue;
    }
    const hunk = HUNK.exec(line);
    if (hunk) {
      oldNo = Number(hunk[1]);
      newNo = Number(hunk[2]);
      const counts = /^@@@? -\d+(?:,(\d+))? \+\d+(?:,(\d+))?/.exec(line);
      oldLeft = counts?.[1] === undefined ? 1 : Number(counts[1]);
      newLeft = counts?.[2] === undefined ? 1 : Number(counts[2]);
      rows.push({ kind: 'hunk', text: line, oldStart: oldNo, newStart: newNo, context: (hunk[3] ?? '').trim() });
      continue;
    }
    oldLeft = 0;
    newLeft = 0;
    if (line.startsWith('diff --git ')) {
      const { from, to } = gitPaths(line);
      file = { kind: 'file', text: line, path: to, ...(from !== to ? { from } : {}) };
      rows.push(file);
      continue;
    }
    if (line.startsWith('rename from ') && file) file.from = line.slice('rename from '.length);
    if (line.startsWith('rename to ') && file) file.path = line.slice('rename to '.length);
    if (line.startsWith('+++ ') && !file) {
      const path = stripPrefix(line.slice(4).split('\t')[0] ?? '');
      if (path !== '/dev/null') {
        file = { kind: 'file', text: line, path };
        rows.push(file);
        continue;
      }
    }
    rows.push({ kind: 'meta', text: line });
  }
  return rows;
}

/** Rows of a computed line diff (whole text before and after), numbered from line 1. */
export function rowsFromLines(lines: readonly { kind: 'same' | 'add' | 'del'; text: string }[]): DiffRow[] {
  let oldNo = 1;
  let newNo = 1;
  return lines.map((l) => (l.kind === 'add'
    ? { kind: 'add', text: l.text, new: newNo++ }
    : l.kind === 'del'
      ? { kind: 'del', text: l.text, old: oldNo++ }
      : { kind: 'ctx', text: l.text, old: oldNo++, new: newNo++ }));
}

/** The old and new number a row shows in the gutter (undefined: that side is empty). */
export function gutter(row: DiffRow): { old?: number; new?: number } {
  if (row.kind === 'add') return { new: row.new };
  if (row.kind === 'del') return { old: row.old };
  if (row.kind === 'ctx') return { old: row.old, new: row.new };
  return {};
}

/** Characters the widest line number needs, so both gutter columns line up. */
export function gutterWidth(rows: readonly DiffRow[]): number {
  let max = 0;
  for (const row of rows) {
    const g = gutter(row);
    max = Math.max(max, g.old ?? 0, g.new ?? 0);
  }
  return Math.max(2, String(max).length);
}

/** True for text that is a unified diff: a hunk header and a file or hunk line. */
export function looksLikeDiff(text: string): boolean {
  return /^@@@? -\d+(?:,\d+)? \+\d+(?:,\d+)? @@/m.test(text) && /^(diff --git |--- |\+\+\+ |@@)/m.test(text);
}

const EXTENSIONS: Record<string, string> = {
  rs: 'rust', ts: 'typescript', tsx: 'typescript', mts: 'typescript', cts: 'typescript', js: 'javascript', jsx: 'javascript', mjs: 'javascript', cjs: 'javascript',
  py: 'python', go: 'go', java: 'java', kt: 'kotlin', cs: 'csharp', rb: 'ruby', php: 'php', swift: 'swift', c: 'c', h: 'c', cpp: 'cpp', hpp: 'cpp', cc: 'cpp',
  json: 'json', yml: 'yaml', yaml: 'yaml', toml: 'toml', md: 'markdown', mdx: 'markdown', mdc: 'markdown', css: 'css', scss: 'scss', html: 'html', xml: 'xml', svg: 'xml',
  sh: 'bash', bash: 'bash', zsh: 'bash', sql: 'sql', lua: 'lua', dart: 'dart', scala: 'scala', ex: 'elixir', exs: 'elixir',
};

/** The language a file's lines are coloured in, from its extension ('' when none is known). */
export function languageOfPath(path: string): string {
  const name = path.split('/').pop() ?? '';
  if (name === 'Dockerfile') return 'dockerfile';
  const ext = name.includes('.') ? name.split('.').pop()!.toLowerCase() : '';
  return EXTENSIONS[ext] ?? '';
}
