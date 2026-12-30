// Calls to ax-admin's own loopback API. Keys go in; they never come back.
// Every answer is checked before it is used: nothing here is cast on trust.
import { hostFrom, UNKNOWN_HOST, type HostInfo, type ManagedBy } from './commands.ts';
import { createLimiter, retryWhenBusy } from './callQueue.ts';
import { toolsFrom, type Tool } from './remoteData.ts';
import type { SignInStatus } from './signIn';
import { jobFrom, updateStatusFrom, type UpdateJob, type UpdateStatus } from './updateModel.ts';
import { folderListingFrom, type FolderListing } from './folderPickerModel.ts';
import { suggestionsFrom, type SourceSuggestions } from './sharedSourceSuggestModel.ts';

export type { Tool } from './remoteData';

export interface Connection {
  id: string;
  name: string;
  url: string;
  auth: 'api_key' | 'oauth';
  clientId: string | null;
  write: boolean;
  /** The project folder on this computer, when AX Admin knows it. */
  folder: string | null;
  active: boolean;
}

export interface RemoteInfo {
  serverName: string;
  serverVersion: string;
  protocolVersion: string;
  /** Version of the AX Admin binary that serves this page. Empty on an older binary. */
  adminVersion: string;
  tools: Tool[];
}

export interface ToolResult {
  text: string;
  structuredContent: unknown;
  isError: boolean;
}

export class ApiError extends Error {
  readonly code: string;
  readonly status: number;
  constructor(status: number, code: string, message: string) {
    super(message);
    this.status = status;
    this.code = code;
  }
}

type Fields = Record<string, unknown>;

function fields(value: unknown): Fields {
  return typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Fields) : {};
}

function text(value: unknown): string {
  return typeof value === 'string' ? value : '';
}

function unexpected(): ApiError {
  return new ApiError(0, 'unexpected_answer', 'ax-admin gave an unexpected answer. Reload this page.');
}

function connectionFrom(value: unknown): Connection {
  const c = fields(value);
  if (typeof c.id !== 'string' || typeof c.name !== 'string' || typeof c.url !== 'string') throw unexpected();
  return {
    id: c.id,
    name: c.name,
    url: c.url,
    auth: c.auth === 'oauth' ? 'oauth' : 'api_key',
    clientId: typeof c.clientId === 'string' ? c.clientId : null,
    write: c.write === true,
    folder: typeof c.folder === 'string' && c.folder ? c.folder : null,
    active: c.active === true,
  };
}

function infoFrom(value: unknown): RemoteInfo {
  const info = fields(value);
  return {
    serverName: text(info.serverName),
    serverVersion: text(info.serverVersion),
    protocolVersion: text(info.protocolVersion),
    adminVersion: text(info.adminVersion),
    tools: toolsFrom(info.tools),
  };
}

let csrf = '';

/** A 403 because the page's request token is no longer the one ax-admin holds (it restarted). */
export function isStaleToken(status: number, data: unknown): boolean {
  if (status !== 403) return false;
  const error = fields(data);
  return /request token/i.test(text(error.error)) || text(error.code) === 'csrf';
}

/** Fired once when ax-admin restarted under an open page and a fresh token did not help. */
export const ADMIN_RESTARTED = 'ax-admin:restarted';

async function send(method: 'GET' | 'POST' | 'PUT' | 'DELETE', path: string, body: unknown, keepalive: boolean): Promise<Response> {
  try {
    return await fetch(`/api${path}`, {
      method,
      headers: {
        ...(body === undefined ? {} : { 'content-type': 'application/json' }),
        ...(method === 'GET' ? {} : { 'x-ax-admin-csrf': csrf }),
      },
      ...(body === undefined ? {} : { body: JSON.stringify(body) }),
      cache: 'no-store',
      keepalive,
    });
  } catch {
    throw new ApiError(0, 'admin_unreachable', 'ax-admin is not running. Start it again and reload this page.');
  }
}

async function request(method: 'GET' | 'POST' | 'PUT' | 'DELETE', path: string, body?: unknown, keepalive = false): Promise<Fields> {
  let response = await send(method, path, body, keepalive);
  let data: unknown = await response.json().catch(() => null);
  // ax-admin restarted under this page: its token is stale. Fetch a fresh one once and try again.
  if (method !== 'GET' && isStaleToken(response.status, data)) {
    const fresh = await send('GET', '/connections', undefined, false).catch(() => null);
    const list = fresh && fresh.ok ? fields(await fresh.json().catch(() => null)) : null;
    if (list && typeof list.csrf === 'string') {
      csrf = list.csrf;
      response = await send(method, path, body, keepalive);
      data = await response.json().catch(() => null);
    }
    if (isStaleToken(response.status, data)) {
      if (typeof window !== 'undefined') window.dispatchEvent(new Event(ADMIN_RESTARTED));
      throw new ApiError(403, 'admin_restarted', 'AX Admin restarted. Reload the page to go on.');
    }
  }
  if (!response.ok) {
    const error = fields(data);
    throw new ApiError(
      response.status,
      text(error.code) || 'error',
      text(error.error) || `Request failed (HTTP ${response.status})`,
    );
  }
  if (typeof data !== 'object' || data === null) throw unexpected();
  return fields(data);
}

export interface ConnectionList {
  connections: Connection[];
  activeId: string | null;
}

export async function listConnections(): Promise<ConnectionList> {
  const data = await request('GET', '/connections');
  if (typeof data.csrf !== 'string' || !Array.isArray(data.connections)) throw unexpected();
  csrf = data.csrf;
  return {
    connections: data.connections.map(connectionFrom),
    activeId: typeof data.activeId === 'string' ? data.activeId : null,
  };
}

/** A project on an Ax remote MCP server running on this computer. */
export interface LocalServer {
  serverId: string;
  name: string;
  url: string;
  publicUrl: string;
  /** Answers now. A stopped one can be started from here. */
  running: boolean;
  /** A connection with this address is already saved. */
  saved: boolean;
  /** The project folder, from the server's configuration. */
  folder: string | null;
  /** AX Admin can add an API key to its configuration itself (it was started from one). */
  canMakeKey: boolean;
}

function localServersFrom(value: unknown): LocalServer[] {
  if (!Array.isArray(value)) return [];
  return value.flatMap((item): LocalServer[] => {
    const s = fields(item);
    if (typeof s.url !== 'string' || typeof s.name !== 'string' || typeof s.serverId !== 'string') return [];
    return [{ serverId: s.serverId, name: s.name, url: s.url, publicUrl: text(s.publicUrl), running: s.running === true, saved: s.saved === true, folder: typeof s.folder === 'string' && s.folder ? s.folder : null, canMakeKey: s.canMakeKey === true }];
  });
}

/** Starts a stopped local server as it last ran; answers with the refreshed list. */
export async function startLocal(serverId: string): Promise<LocalServer[]> {
  return localServersFrom((await request('POST', `/discover/${encodeURIComponent(serverId)}/start`, {})).servers);
}

/** Restarts a running local server on the `ax` program now on disk; answers with the refreshed list. */
export async function restartLocal(serverId: string): Promise<LocalServer[]> {
  return localServersFrom((await request('POST', `/discover/${encodeURIComponent(serverId)}/restart`, {})).servers);
}

/**
 * Connects to a project served on this computer without a pasted key: AX Admin adds a new admin
 * key to the server's configuration, restarts it so it loads the key, and saves the connection.
 * An address that is already saved becomes the active connection.
 */
export async function connectLocal(serverId: string, url: string, name?: string): Promise<Connection> {
  return connectionFrom((await request('POST', `/discover/${encodeURIComponent(serverId)}/connect`, { url, ...(name ? { name } : {}) })).connection);
}

/** Remote MCP servers running on this computer. Never fails: none found is an empty list. */
export async function discoverLocal(): Promise<LocalServer[]> {
  try {
    return localServersFrom((await request('GET', '/discover')).servers);
  } catch {
    return [];
  }
}

type KeyAuth = { type: 'api_key'; key: string };

/** Tests a saved connection as it is saved, or a new address and key. */
export async function testConnection(input: { id: string } | { name: string; url: string; auth: KeyAuth }): Promise<RemoteInfo> {
  return infoFrom((await request('POST', '/connections/test', input)).info);
}

export async function createConnection(input: { name: string; url: string; auth: KeyAuth }): Promise<Connection> {
  return connectionFrom((await request('POST', '/connections', input)).connection);
}

export async function updateConnection(id: string, input: { name?: string; url?: string; auth?: KeyAuth }): Promise<Connection> {
  return connectionFrom((await request('PUT', `/connections/${encodeURIComponent(id)}`, input)).connection);
}

export async function removeConnection(id: string): Promise<void> {
  await request('DELETE', `/connections/${encodeURIComponent(id)}`);
}

export async function activateConnection(id: string): Promise<void> {
  await request('POST', `/connections/${encodeURIComponent(id)}/activate`, {});
}

/** Stops using the active connection. Nothing is removed; the connect screen comes back. */
export async function disconnectConnection(): Promise<void> {
  await request('POST', '/connections/disconnect', {});
}

export interface StartedSignIn {
  id: string;
  authorizationUrl: string;
}

export async function startLogin(input: { name: string; url: string; clientId: string; write: boolean; admin: boolean }): Promise<StartedSignIn> {
  const data = await request('POST', '/login', input);
  if (typeof data.id !== 'string' || typeof data.authorizationUrl !== 'string') throw unexpected();
  // Only ever opened as a web page.
  if (!/^https:\/\//i.test(data.authorizationUrl)) throw unexpected();
  return { id: data.id, authorizationUrl: data.authorizationUrl };
}

export async function loginStatus(id: string): Promise<SignInStatus> {
  const data = await request('GET', `/login/${encodeURIComponent(id)}`);
  if (data.state === 'pending' || data.state === 'ready') return { state: data.state };
  return { state: 'failed', message: text(data.message) || 'Sign-in failed.' };
}

export async function completeLogin(id: string): Promise<{ state: 'connected'; connection: Connection } | { state: 'failed'; message: string }> {
  const data = await request('POST', `/login/${encodeURIComponent(id)}/complete`, {});
  if (data.state === 'connected') return { state: 'connected', connection: connectionFrom(data.connection) };
  return { state: 'failed', message: text(data.message) || 'Sign-in failed.' };
}

/** `leaving`: the page is going away; the request must outlive it. */
export async function cancelLogin(id: string, leaving = false): Promise<void> {
  await request('DELETE', `/login/${encodeURIComponent(id)}`, undefined, leaving);
}

/** The active environment: what it is and which tools it offers this connection. */
/** The light check of the active environment: the HTTP status of its `/health`, or null with a reason. */
export async function remoteHealth(): Promise<{ connection: string; status: number | null; error: string | null }> {
  const data = await request('GET', '/remote/health');
  return {
    connection: typeof data.connection === 'string' ? data.connection : '',
    status: typeof data.status === 'number' ? data.status : null,
    error: typeof data.error === 'string' ? data.error : null,
  };
}

export async function remoteInfo(): Promise<{ info: RemoteInfo; connection: Connection }> {
  const data = await request('GET', '/remote/info');
  return { info: infoFrom(data), connection: connectionFrom(data.connection) };
}

/** Calls in flight per connection: the server answers an observer's reads on four engines at once (its own and three spares) and takes four requests per signed-in user. */
const CALLS_PER_CONNECTION = 4;
const queues = new Map<string, ReturnType<typeof createLimiter>>();
const isBusy = (error: unknown) => error instanceof ApiError && error.status === 429;

/** Runs a tool for `connectionId`. Refused when another connection is active by now. */
async function callToolOnce(connectionId: string, name: string, args: Record<string, unknown>): Promise<ToolResult> {
  let queue = queues.get(connectionId);
  if (!queue) {
    queue = createLimiter(CALLS_PER_CONNECTION);
    queues.set(connectionId, queue);
  }
  const data = await queue(() => retryWhenBusy(
    () => request('POST', `/remote/tools/${encodeURIComponent(name)}`, { connection: connectionId, arguments: args }),
    isBusy,
  ));
  return { text: text(data.text), structuredContent: data.structuredContent ?? null, isError: data.isError === true };
}

/** The cache id when the server replaced a large answer with a short stub. */
export function stubId(result: ToolResult): string | null {
  const id = fields(result.structuredContent).contextCacheId;
  return typeof id === 'string' && /^cc_[0-9a-f]{8,64}$/.test(id) ? id : null;
}

const EXPAND_CHUNK = 12_000;
const EXPAND_MAX_CHARS = 8_000_000;

/**
 * Servers keep agents' context small by replacing a large answer with a stub
 * that holds a cache id. A page needs the real data, so the full body is read
 * back with ax_expand; a JSON body becomes the structured content again.
 */
/**
 * The cached reply inside one ax_expand page. The server adds footers after it
 * ("more remains", a token-budget note); newer servers say how many characters
 * are the reply (`chars`, in Unicode code points), older ones are cut at their footers.
 */
export function expandedPart(part: ToolResult): string {
  const f = fields(part.structuredContent);
  if (typeof f.chars === 'number' && f.chars >= 0) return Array.from(part.text).slice(0, f.chars).join('');
  let text = part.text;
  const more = text.lastIndexOf('\n\n[ax context cache] more remains;');
  if (more >= 0) text = text.slice(0, more);
  const budget = text.lastIndexOf('\n\n[ax] ');
  if (budget >= 0 && !text.slice(budget + 2).includes('\n\n')) text = text.slice(0, budget);
  return text;
}

async function expandStub(connectionId: string, id: string, stub: ToolResult): Promise<ToolResult> {
  let body = '';
  let offset: number | null = 0;
  while (offset !== null && body.length < EXPAND_MAX_CHARS) {
    const part = await callToolOnce(connectionId, 'ax_expand', { id, offset, limit: EXPAND_CHUNK });
    if (part.isError) return stub;
    body += expandedPart(part);
    const next: unknown = fields(part.structuredContent).nextOffset;
    offset = typeof next === 'number' && next > offset ? next : null;
  }
  // A Markdown answer has no JSON object: the text is the content.
  return { text: body, structuredContent: jsonObjectIn(body), isError: false };
}

/**
 * Some tools answer with their JSON as text only (the server's lean mode drops
 * the structured copy). That text is the data, so it becomes the structured content.
 */
export function withJsonText(result: ToolResult): ToolResult {
  if (result.structuredContent !== null || result.isError) return result;
  const parsed = jsonObjectIn(result.text);
  return parsed ? { ...result, structuredContent: parsed } : result;
}

/**
 * The JSON object in a tool answer. Older servers put notes around it (a
 * warning about files waiting to be indexed, a token-budget line); the object
 * itself starts on its own line with "{" and ends with the last "}".
 */
export function jsonObjectIn(text: string): Record<string, unknown> | null {
  const tryParse = (body: string): Record<string, unknown> | null => {
    try {
      const parsed: unknown = JSON.parse(body);
      return parsed && typeof parsed === 'object' && !Array.isArray(parsed) ? (parsed as Record<string, unknown>) : null;
    } catch {
      return null;
    }
  };
  const body = text.trim();
  if (body.startsWith('{')) {
    const whole = tryParse(body);
    if (whole) return whole;
  }
  const start = body.startsWith('{') ? 0 : body.indexOf('\n{') + 1;
  const end = body.lastIndexOf('}');
  if (start <= 0 && !body.startsWith('{')) return null;
  return end > start ? tryParse(body.slice(start, end + 1)) : null;
}

/**
 * A repeated graph call in one chat answers with a short "[ax cache hit]" note that
 * points an agent at its earlier answer. A page has no earlier answer to look at.
 */
export function isReuseHit(result: ToolResult): boolean {
  return !result.isError && result.text.trimStart().startsWith('[ax cache hit]');
}

export async function callTool(connectionId: string, name: string, args: Record<string, unknown>): Promise<ToolResult> {
  let raw = await callToolOnce(connectionId, name, args);
  // The page asks again with fresh: true, which skips that cache.
  if (isReuseHit(raw)) raw = await callToolOnce(connectionId, name, { ...args, fresh: true });
  const result = withJsonText(raw);
  const id = name === 'ax_expand' ? null : stubId(result);
  return id ? expandStub(connectionId, id, result) : result;
}

/** Whether a newer release exists and how a running update goes. Never fails: null when unknown. */
export async function updateStatus(refresh = false, processes = false): Promise<UpdateStatus | null> {
  const query = [refresh && 'refresh=1', processes && 'processes=1'].filter(Boolean).join('&');
  try {
    return updateStatusFrom(await request('GET', query ? `/update?${query}` : '/update'));
  } catch {
    return null;
  }
}

/** Starts the update of ax and AX Admin on this computer. */
export async function startUpdate(serverVersion: string): Promise<UpdateJob> {
  const data = await request('POST', '/update', serverVersion ? { serverVersion } : {});
  return jobFrom(data.job);
}

// ----------------------------------------------------------- environments --

/** This computer, as ax-admin detects it, for the commands the pages show. */
export async function getHost(): Promise<HostInfo> {
  try {
    return hostFrom(await request('GET', '/host'));
  } catch {
    return UNKNOWN_HOST;
  }
}

/** What runs on an environment's port. */
export interface EnvStatus {
  state: 'running' | 'unhealthy' | 'stopped' | 'other';
  pid: number | null;
  program: string | null;
  command: string | null;
  cwd: string | null;
  uptimeSecs: number | null;
  version: string | null;
  health: number | null;
  healthError: string | null;
  managed: ManagedBy | null;
  startedHere: boolean;
  config: string | null;
  log: string | null;
}

export interface EnvLink { id: string; name: string; url: string; active: boolean }
export interface EnvProject { name: string; url: string; projectId: string }

/** A saved environment (`id` set) or another ax that announces itself (`id` null). */
/** `last`: the version that last ran `ax init`, null when none was recorded. `version`: the installed ax. */
export interface InitDue { last: string | null; version: string }

export interface LocalEnvironment {
  id: string | null;
  name: string;
  folder: string | null;
  port: number;
  config: string | null;
  configExists: boolean;
  folderExists: boolean;
  /** The folder has `.ax/ax.db`: `ax init` ran there. */
  initialized: boolean;
  /** The installed ax is newer than the last `ax init` here; null when nothing is due. */
  initDue: InitDue | null;
  status: EnvStatus;
  connections: EnvLink[];
  projects: EnvProject[];
}

export interface EnvironmentList {
  host: HostInfo;
  file: string | null;
  environments: LocalEnvironment[];
  found: LocalEnvironment[];
  suggestedPort: number | null;
}

const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
const strOrNull = (v: unknown): string | null => (typeof v === 'string' && v ? v : null);

function statusFrom(value: unknown): EnvStatus {
  const s = fields(value);
  const state = s.state === 'running' || s.state === 'unhealthy' || s.state === 'other' ? s.state : 'stopped';
  const m = s.managed && typeof s.managed === 'object' ? fields(s.managed) : null;
  return {
    state,
    pid: num(s.pid),
    program: strOrNull(s.program),
    command: strOrNull(s.command),
    cwd: strOrNull(s.cwd),
    uptimeSecs: num(s.uptimeSecs),
    version: strOrNull(s.version),
    health: num(s.health),
    healthError: strOrNull(s.healthError),
    managed: m ? { by: text(m.by), name: text(m.name), axStack: m.axStack === true, uid: num(m.uid) } : null,
    startedHere: s.startedHere === true,
    config: strOrNull(s.config),
    log: strOrNull(s.log),
  };
}

/** Reads one row of the environments answer. */
function initDueFrom(value: unknown): InitDue | null {
  const d = fields(value);
  return typeof d.version === 'string' && d.version ? { last: strOrNull(d.lastVersion), version: d.version } : null;
}

export function environmentFrom(value: unknown): LocalEnvironment | null {
  const e = fields(value);
  const port = num(e.port);
  if (port === null) return null;
  const list = <T>(v: unknown, f: (x: Fields) => T | null): T[] => (Array.isArray(v) ? v.flatMap((x) => { const r = f(fields(x)); return r ? [r] : []; }) : []);
  return {
    id: strOrNull(e.id),
    name: text(e.name) || `Port ${port}`,
    folder: strOrNull(e.folder),
    port,
    config: strOrNull(e.config),
    configExists: e.configExists !== false,
    folderExists: e.folderExists !== false,
    initialized: e.initialized !== false,
    initDue: initDueFrom(e.initDue),
    status: statusFrom(e.status),
    connections: list(e.connections, (c) => (typeof c.id === 'string' ? { id: c.id, name: text(c.name), url: text(c.url), active: c.active === true } : null)),
    projects: list(e.projects, (p) => (typeof p.url === 'string' ? { name: text(p.name), url: p.url, projectId: text(p.projectId) } : null)),
  };
}

export async function listEnvironments(): Promise<EnvironmentList> {
  const data = await request('GET', '/environments');
  const rows = (v: unknown) => (Array.isArray(v) ? v.flatMap((x) => { const r = environmentFrom(x); return r ? [r] : []; }) : []);
  return {
    host: hostFrom(data.host),
    file: strOrNull(data.file),
    environments: rows(data.environments),
    found: rows(data.found),
    suggestedPort: num(data.suggestedPort),
  };
}

export interface EnvironmentInput { name?: string | undefined; folder: string; port: number; config?: string | undefined }

export async function createEnvironment(input: EnvironmentInput): Promise<string> {
  return text((await request('POST', '/environments', input)).id);
}

export async function updateEnvironment(id: string, input: EnvironmentInput): Promise<void> {
  await request('PUT', `/environments/${encodeURIComponent(id)}`, input);
}

export async function removeEnvironment(id: string): Promise<void> {
  await request('DELETE', `/environments/${encodeURIComponent(id)}`);
}

export async function controlEnvironment(id: string, action: 'start' | 'stop' | 'restart', confirm = false): Promise<void> {
  await request('POST', `/environments/${encodeURIComponent(id)}/${action}`, confirm ? { confirm: true } : {});
}

export interface InitOptions { profiles: string[]; ides: { id: string; label: string }[]; axFound: boolean }

export async function initOptions(): Promise<InitOptions> {
  const d = await request('GET', '/init');
  return {
    profiles: Array.isArray(d.profiles) ? d.profiles.filter((p): p is string => typeof p === 'string') : ['existing', 'clean', 'recommended', 'full', 'custom', 'import'],
    ides: Array.isArray(d.ides) ? d.ides.flatMap((x) => { const f = fields(x); return typeof f.id === 'string' ? [{ id: f.id, label: text(f.label) || f.id }] : []; }) : [],
    axFound: d.axFound !== false,
  };
}

export interface InitRequest { folder: string; mode?: 'mcp' | 'cli'; extras?: string[]; profile: string; workspace: boolean; /** Left out: an existing project keeps its git hooks as they are. */ hooks?: boolean; ides: string[] | null; rerun: boolean; servePort: number | null; statusline: boolean; select?: string[]; import?: string | null; sharedPolicy?: string | null }

export interface InitJob {
  id: string;
  state: 'running' | 'done' | 'failed';
  folder: string;
  port: number | null;
  commands: string[];
  lines: string[];
  next: number;
  error: string | null;
  canConnect: boolean;
  configExists: boolean;
  projectUrl: string | null;
}

function initJobFrom(d: Fields): InitJob {
  const state = d.state === 'done' || d.state === 'failed' ? d.state : 'running';
  return {
    id: text(d.id),
    state,
    folder: text(d.folder),
    port: num(d.port),
    commands: Array.isArray(d.commands) ? d.commands.filter((c): c is string => typeof c === 'string') : [],
    lines: Array.isArray(d.lines) ? d.lines.filter((c): c is string => typeof c === 'string') : [],
    next: num(d.next) ?? 0,
    error: strOrNull(d.error),
    canConnect: d.canConnect === true,
    configExists: d.configExists === true,
    projectUrl: strOrNull(d.projectUrl),
  };
}

export async function startInit(input: InitRequest): Promise<InitJob> {
  return initJobFrom(await request('POST', '/init', input));
}

export async function initJob(id: string, from: number): Promise<InitJob> {
  return initJobFrom(await request('GET', `/init/${encodeURIComponent(id)}?from=${from}`));
}

export async function connectInit(id: string, name?: string): Promise<void> {
  await request('POST', `/init/${encodeURIComponent(id)}/connect`, name ? { name } : {});
}

/** The folders inside `path` on this computer (the home folder when none), for the folder picker. */
export async function listFolders(path: string | null, hidden = false): Promise<FolderListing> {
  const q = new URLSearchParams();
  if (path) q.set('path', path);
  if (hidden) q.set('hidden', 'true');
  const listing = folderListingFrom(await request('GET', `/folders${q.size ? `?${q}` : ''}`));
  if (!listing) throw new Error('AX Admin sent no folder list');
  return listing;
}

export async function freePort(): Promise<number | null> {
  return num((await request('GET', '/environments/free-port')).port);
}

/** A saved connection as a shared ax server: whether its team policy is pulled, and the last pull. */
export interface SharedServer {
  id: string;
  name: string;
  url: string;
  active: boolean;
  enabled: boolean;
  syncedAt: number | null;
  triedAt: number | null;
  error: string | null;
  project: string | null;
  items: number;
}

/** A shared global location of this computer (`~/.ax/shared-sources.json`). */
export interface SharedSource {
  id: string;
  name: string;
  kind: 'folder' | 'git' | string;
  path: string;
  remote: string | null;
  lastSynced: number | null;
  lastError: string | null;
}

const optNum = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
const optStr = (v: unknown): string | null => (typeof v === 'string' && v !== '' ? v : null);

function sharedServerFrom(v: unknown): SharedServer | null {
  if (typeof v !== 'object' || v === null) return null;
  const o = v as Record<string, unknown>;
  if (typeof o.id !== 'string') return null;
  return {
    id: o.id,
    name: typeof o.name === 'string' ? o.name : o.id,
    url: typeof o.url === 'string' ? o.url : '',
    active: o.active === true,
    enabled: o.enabled === true,
    syncedAt: optNum(o.syncedAt),
    triedAt: optNum(o.triedAt),
    error: optStr(o.error),
    project: optStr(o.project),
    items: optNum(o.items) ?? 0,
  };
}

function sharedSourcesFrom(data: Fields): SharedSource[] {
  const list = Array.isArray(data.sources) ? data.sources : [];
  return list.flatMap((v): SharedSource[] => {
    if (typeof v !== 'object' || v === null) return [];
    const o = v as Record<string, unknown>;
    if (typeof o.id !== 'string') return [];
    return [{
      id: o.id,
      name: typeof o.name === 'string' ? o.name : o.id,
      kind: typeof o.kind === 'string' ? o.kind : 'folder',
      path: typeof o.path === 'string' ? o.path : '',
      remote: optStr(o.remote),
      lastSynced: optNum(o.lastSynced),
      lastError: optStr(o.lastError),
    }];
  });
}

export async function listSharedServers(): Promise<SharedServer[]> {
  const data = await request('GET', '/shared-servers');
  return (Array.isArray(data.servers) ? data.servers : []).map(sharedServerFrom).filter((s): s is SharedServer => s !== null);
}

export async function setSharedServer(id: string, enabled: boolean): Promise<SharedServer | null> {
  return sharedServerFrom(await request('PUT', `/shared-servers/${encodeURIComponent(id)}`, { enabled }));
}

export async function syncSharedServer(id: string): Promise<SharedServer | null> {
  return sharedServerFrom(await request('POST', `/shared-servers/${encodeURIComponent(id)}/sync`));
}

/** The cached items of every shared server, as `ax_policy_index action=shared` takes them. */
export async function sharedServerItems(): Promise<Record<string, unknown>[]> {
  const data = await request('GET', '/shared-servers/items');
  return Array.isArray(data.items) ? (data.items.filter((x) => typeof x === 'object' && x !== null) as Record<string, unknown>[]) : [];
}

/** Synced drives and folders here that look like a shared location, to offer in the Sources blade. */
export async function sharedSourceSuggestions(scan = false): Promise<SourceSuggestions> {
  return suggestionsFrom(await request('GET', `/shared-sources/suggestions${scan ? '?scan=true' : ''}`));
}

export async function listSharedSources(): Promise<SharedSource[]> {
  return sharedSourcesFrom(await request('GET', '/shared-sources'));
}

export async function addSharedSource(location: string, name?: string): Promise<SharedSource[]> {
  return sharedSourcesFrom(await request('POST', '/shared-sources', name ? { location, name } : { location }));
}

export async function removeSharedSource(id: string): Promise<SharedSource[]> {
  return sharedSourcesFrom(await request('DELETE', `/shared-sources/${encodeURIComponent(id)}`));
}

export async function syncSharedSource(id: string): Promise<SharedSource[]> {
  return sharedSourcesFrom(await request('POST', `/shared-sources/${encodeURIComponent(id)}/sync`));
}
