// Splits a shell command into coloured parts for the copy blocks: the program
// name, its flags and quoted text. The parts joined together are the command
// again, so the shown text and the copied text never differ.

export type ShellTokenKind = 'command' | 'flag' | 'string' | 'text';

export interface ShellToken {
  kind: ShellTokenKind;
  text: string;
}

// Whitespace, a quoted string, an operator that starts a new command, a word,
// and last any single character the others left over (an unclosed quote).
const PART = /(\s+)|("[^"]*"|'[^']*')|(&&|\|\||[|;])|([^\s"'|;&]+)|([\s\S])/g;

export function shellTokens(command: string): ShellToken[] {
  const tokens: ShellToken[] = [];
  const push = (kind: ShellTokenKind, text: string) => {
    const last = tokens[tokens.length - 1];
    if (last && last.kind === kind && kind === 'text') last.text += text;
    else tokens.push({ kind, text });
  };
  // The first word of the line, and of each command after an operator.
  let expectCommand = true;
  for (const match of command.matchAll(PART)) {
    const [, space, quoted, operator, word, other] = match;
    if (space !== undefined) push('text', space);
    else if (quoted !== undefined) {
      push('string', quoted);
      expectCommand = false;
    } else if (operator !== undefined) {
      push('text', operator);
      expectCommand = true;
    } else if (word !== undefined) {
      // `KEY=value` before a command sets a variable; the command follows it.
      if (expectCommand && /^[A-Za-z_][A-Za-z0-9_]*=/.test(word)) push('text', word);
      else if (expectCommand) {
        push('command', word);
        expectCommand = false;
      } else push(word.startsWith('-') ? 'flag' : 'text', word);
    } else if (other !== undefined) push('text', other);
  }
  return tokens;
}
