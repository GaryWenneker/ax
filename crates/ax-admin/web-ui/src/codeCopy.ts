// The copy button of a code block, and which fence names mean shell. Pure, so
// the tests run in node.

const SHELL_NAMES: ReadonlySet<string> = new Set(['sh', 'bash', 'shell', 'zsh', 'console', 'shell-session', 'shellsession', 'terminal', 'fish', 'ksh', 'cmd', 'bat', 'powershell', 'ps', 'ps1', 'pwsh']);

/** True when a fence or language name is a shell. */
export function isShellLanguage(language: string): boolean {
  return SHELL_NAMES.has(language.trim().toLowerCase());
}

export type CopyState = 'idle' | 'copied' | 'failed';

/** What the copy button says: its accessible name, and the short confirmation beside the icon. */
export function copiedLabel(state: CopyState): { aria: string; text: string } {
  if (state === 'copied') return { aria: 'Copied', text: 'Copied' };
  if (state === 'failed') return { aria: 'Copying is not allowed here; select the text and press Ctrl+C or ⌘C', text: 'Select and copy by hand' };
  return { aria: 'Copy', text: '' };
}
