// What the "Connect an IDE" section knows without React: the entry each MCP
// client needs for this project, in the formats of the remote MCP guide. An
// entry names the address only; it never holds a credential.

export type ClientId = 'cursor' | 'vscode' | 'claude-code' | 'proxy';

export interface ClientDef {
  id: ClientId;
  label: string;
  /** Where the entry goes. */
  file: string;
  about: string;
}

export const CLIENTS: readonly ClientDef[] = [
  { id: 'cursor', label: 'Cursor', file: '.cursor/mcp.json', about: 'Direct HTTP. Cursor signs in through its own flow.' },
  { id: 'vscode', label: 'VS Code', file: '.vscode/mcp.json', about: 'Direct HTTP, under "servers".' },
  { id: 'claude-code', label: 'Claude Code', file: '.mcp.json', about: 'Direct HTTP, in the project folder.' },
  { id: 'proxy', label: 'Other clients (Ax proxy)', file: 'the MCP settings of the client', about: 'For clients that only start a local program. Sign in on that computer first with "ax mcp remote login".' },
];

/** `ax-<project id>` from a project address, or `ax-remote` when it names none. */
export function serverName(url: string): string {
  let id = '';
  try {
    id = decodeURIComponent(/^\/projects\/([^/]+)\/mcp\/?$/.exec(new URL(url).pathname)?.[1] ?? '');
  } catch {
    // Not an address: the general name.
  }
  const slug = id.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '');
  return slug ? `ax-${slug}` : 'ax-remote';
}

/** The entry to merge into the client's file, as pretty JSON with a final newline. */
export function entryFor(client: ClientId, url: string): string {
  const name = serverName(url);
  const entry = (() => {
    switch (client) {
      case 'cursor':
        return { mcpServers: { [name]: { url } } };
      case 'vscode':
        return { servers: { [name]: { type: 'http', url } } };
      case 'claude-code':
        return { mcpServers: { [name]: { type: 'http', url } } };
      case 'proxy':
        return { mcpServers: { [name]: { command: 'ax', args: ['mcp', 'remote', 'proxy', '--url', url] } } };
    }
  })();
  return `${JSON.stringify(entry, null, 2)}\n`;
}

/** The project address the server reports, else the address of the connection. */
export function projectAddress(remote: unknown, connectionUrl: string): string {
  const reported = typeof remote === 'object' && remote !== null ? (remote as { project_url?: unknown }).project_url : undefined;
  return typeof reported === 'string' && /^https?:\/\//i.test(reported) ? reported : connectionUrl;
}
