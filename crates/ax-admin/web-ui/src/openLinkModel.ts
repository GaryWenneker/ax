// A link that opens a chat in the IDE it ran in (F-038). ax keeps chat and
// session ids; where the vendor has a link scheme that opens one chat, the
// session badge links to it. Every other vendor keeps a badge without a link,
// never a link that might be broken. The rules match ax-usage `open_link.rs`.

/** A link that opens a chat, and the IDE it opens in. */
export interface OpenLink {
  url: string;
  ide: string;
}

/** The schemes an open link may use; anything else is never shown as a link. */
export const OPEN_LINK_SCHEMES: readonly string[] = ['vscode', 'vscode-insiders'];

/** `url` when it is an IDE link of a known scheme, else null (also for `javascript:` and web links). */
export function safeOpenLink(url: unknown): string | null {
  if (typeof url !== 'string') return null;
  const trimmed = url.trim();
  const scheme = /^([a-z][a-z0-9+.-]*):\/\//i.exec(trimmed)?.[1]?.toLowerCase();
  if (!scheme || !OPEN_LINK_SCHEMES.includes(scheme)) return null;
  if (/[\s"'<>`]/.test(trimmed)) return null;
  return trimmed;
}

/** The link a session row carries (`openLink`, `openIde`), when it is safe to show. */
export function openLinkFrom(raw: { openLink?: unknown; openIde?: unknown }): OpenLink | null {
  const url = safeOpenLink(raw.openLink);
  if (!url) return null;
  const ide = typeof raw.openIde === 'string' && raw.openIde.trim() ? raw.openIde.trim() : 'the IDE';
  return { url, ide };
}

/** The chat folder id under `.copilot/chats` in `dir` (either slash). */
function copilotAgentsChat(dir: string): string | null {
  const parts = dir.split(/[\\/]/).filter(Boolean);
  for (let i = 0; i + 2 < parts.length; i++) {
    if (parts[i]!.toLowerCase() === '.copilot' && parts[i + 1]!.toLowerCase() === 'chats') {
      const id = parts[i + 2]!.trim();
      return /^[A-Za-z0-9_-]{1,128}$/.test(id) ? id : null;
    }
  }
  return null;
}

/**
 * The link that opens a chat from what History knows about it: its agent and
 * the folder it ran in. A Copilot chat of the VS Code Agents window runs in
 * `~/.copilot/chats/<chat id>` and opens with
 * `vscode://agents/agent-host-session/ahp-session/<chat id>`. Null for every
 * vendor without a known scheme.
 */
export function ideOpenLink(agent: string | null | undefined, sourceDir: string | null | undefined): OpenLink | null {
  const who = (agent ?? '').trim().toLowerCase();
  if ((who === '' || who === 'copilot') && sourceDir) {
    const chat = copilotAgentsChat(sourceDir);
    if (chat) return { url: `vscode://agents/agent-host-session/ahp-session/${chat}`, ide: 'VS Code' };
  }
  return null;
}
