// Splits a shell command into coloured parts: the program name, its flags,
// quoted text, placeholders such as `<id>`, variables, comments and operators.
// The parts joined together are the command again, so the shown text and the
// copied text never differ.

export type ShellTokenKind = 'command' | 'flag' | 'string' | 'placeholder' | 'variable' | 'comment' | 'operator' | 'text';

export interface ShellToken {
  kind: ShellTokenKind;
  text: string;
}

// Whitespace (a line break on its own), a comment, a quoted string, a placeholder,
// a variable, an operator that starts a new command, a word, and last any single
// character the others left over (an unclosed quote, a redirect).
const PART = /(\n)|([ \t\r]+)|((?<![^\s;|&])#[^\n]*)|("(?:\\.|[^"\\])*"|'[^']*')|(<[A-Za-z][\w.:-]*(?: [\w.:-]+)*>)|(\$\{[^}\n]*\}|\$[A-Za-z_][A-Za-z0-9_]*|\$[0-9@#?*!$-])|(&&|\|\||[|;])|([^\s"'|;&<>$]+(?:\$[^\s"'|;&<>]*)?)|([\s\S])/g;

export function shellTokens(command: string): ShellToken[] {
  const tokens: ShellToken[] = [];
  const push = (kind: ShellTokenKind, text: string) => {
    const last = tokens[tokens.length - 1];
    if (last && last.kind === kind && kind === 'text') last.text += text;
    else tokens.push({ kind, text });
  };
  // The first word of the line, and of each command after an operator.
  let expectCommand = true;
  // A line that ends in a backslash goes on with the same command.
  let continued = false;
  for (const match of command.matchAll(PART)) {
    const [, newline, space, comment, quoted, placeholder, variable, operator, word, other] = match;
    if (newline !== undefined) {
      push('text', newline);
      if (!continued) expectCommand = true;
      continued = false;
      continue;
    }
    if (space !== undefined) { push('text', space); continue; }
    continued = false;
    if (comment !== undefined) push('comment', comment);
    else if (quoted !== undefined) {
      push('string', quoted);
      expectCommand = false;
    } else if (placeholder !== undefined) {
      push('placeholder', placeholder);
      expectCommand = false;
    } else if (variable !== undefined) {
      push('variable', variable);
    } else if (operator !== undefined) {
      push('operator', operator);
      expectCommand = true;
    } else if (word !== undefined) {
      if (word === '\\') { push('text', word); continued = true; continue; }
      // A prompt sign before a command, as in a console transcript.
      if (expectCommand && (word === '$' || word === '>' || word === '%')) push('operator', word);
      // `KEY=value` before a command sets a variable; the command follows it.
      else if (expectCommand && /^[A-Za-z_][A-Za-z0-9_]*=/.test(word)) push('variable', word);
      else if (expectCommand) {
        push('command', word);
        expectCommand = false;
      } else push(word.startsWith('-') ? 'flag' : 'text', word);
    } else if (other !== undefined) {
      if (other === '\\') continued = true;
      if (other === '$' && expectCommand) push('operator', other);
      else push('text', other);
    }
  }
  return tokens;
}

function escapeHtml(text: string): string {
  return text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
}

/** The command as escaped HTML with one `sh-<kind>` span per coloured part. */
export function shellHtml(command: string): string {
  return shellTokens(command).map((t) => (t.kind === 'text' ? escapeHtml(t.text) : `<span class="sh-${t.kind}">${escapeHtml(t.text)}</span>`)).join('');
}

// Programs a command block in a skill, a rule or an answer usually starts with.
const KNOWN = /^(?:\$\s+)?(?:sudo\s+)?(ax|ax-admin|git|gh|az|npm|npx|pnpm|yarn|node|cargo|rustup|docker|kubectl|curl|wget|brew|apt|apt-get|pip|pip3|python3?|uv|go|make|cd|ls|cat|echo|export|mkdir|rm|cp|mv|chmod|grep|rg|find|sed|awk|tar|ssh|scp|dotnet|mvn|gradle|java|deno|bun|claude|codex|code|open|source|set|env|printf|tee|jq|sqlite3|psql|terraform|helm|vercel|netlify|wrangler|aws|gcloud)(?:\s|$)/;

/**
 * True when a text nobody named a language for reads as shell commands: each
 * non-empty line, comments aside, starts with a known program, a `$ ` prompt,
 * a variable assignment or continues the line above.
 */
export function looksLikeShell(text: string): boolean {
  const lines = text.split(/\r?\n/).map((l) => l.trim()).filter((l) => l && !l.startsWith('#'));
  if (lines.length === 0 || lines.length > 40) return false;
  // One command line of any program: a lower-case word, then a --flag (`preflight --prompt …`).
  if (lines.length === 1 && /^[a-z][\w.-]*(\s+[a-z][\w.:/-]*)*\s+--[a-z][\w-]*(\s|=|$)/.test(lines[0]!)) return true;
  let previousContinues = false;
  for (const line of lines) {
    const ok = previousContinues || KNOWN.test(line) || /^\$\s+\S/.test(line) || /^[A-Z_][A-Z0-9_]*=\S*\s+\S/.test(line);
    if (!ok) return false;
    previousContinues = line.endsWith('\\') || line.endsWith('&&') || line.endsWith('|');
  }
  return true;
}
