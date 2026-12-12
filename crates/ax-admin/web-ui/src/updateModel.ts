// The update banner: what AX Admin's server says about new releases, read
// defensively, and what the banner shows from it.

export interface UpdateStep {
  id: string;
  label: string;
  state: 'pending' | 'running' | 'done' | 'skipped' | 'failed';
  detail: string;
}

export interface UpdateJob {
  state: 'idle' | 'running' | 'done' | 'failed' | 'restarting';
  target: string;
  steps: UpdateStep[];
  message: string;
  log: string[];
}

/** An ax process the update stops first. */
export interface AxProcess {
  pid: number;
  kind: 'server' | 'stdio' | 'shortLived' | 'helper' | 'thisAdmin';
  /** The command line, secret option values hidden by the server. */
  shown: string;
}

export interface UpdateStatus {
  /** Only when asked with `processes=1`: what the update stops. */
  processes: AxProcess[];
  /** Changes when AX Admin restarts. */
  instance: string;
  program: string;
  adminVersion: string;
  /** The ax on this computer (AX Admin itself under `ax admin`). */
  ax: { version: string; path: string; headless: boolean } | null;
  /** The newest release; null when unknown (offline). */
  latest: string | null;
  releaseNotes: string | null;
  updateAvailable: boolean;
  canUpdate: boolean;
  /** Why the button cannot update here. */
  blocked: string | null;
  serverIsLocal: boolean;
  remoteCommand: string;
  remoteCommandWindows: string;
  job: UpdateJob;
}

type Fields = Record<string, unknown>;
const fields = (v: unknown): Fields => (typeof v === 'object' && v !== null && !Array.isArray(v) ? (v as Fields) : {});
const text = (v: unknown): string => (typeof v === 'string' ? v : '');
const textOrNull = (v: unknown): string | null => (typeof v === 'string' && v ? v : null);

const STEP_STATES = ['pending', 'running', 'done', 'skipped', 'failed'] as const;
const JOB_STATES = ['idle', 'running', 'done', 'failed', 'restarting'] as const;

function oneOf<T extends string>(value: unknown, allowed: readonly T[], fallback: T): T {
  return typeof value === 'string' && (allowed as readonly string[]).includes(value) ? (value as T) : fallback;
}

export function jobFrom(value: unknown): UpdateJob {
  const j = fields(value);
  return {
    state: oneOf(j.state, JOB_STATES, 'idle'),
    target: text(j.target),
    steps: Array.isArray(j.steps)
      ? j.steps.map((s) => {
          const f = fields(s);
          return { id: text(f.id), label: text(f.label), state: oneOf(f.state, STEP_STATES, 'pending'), detail: text(f.detail) };
        })
      : [],
    message: text(j.message),
    log: Array.isArray(j.log) ? j.log.filter((l): l is string => typeof l === 'string') : [],
  };
}

/** Only https links to the project's releases are shown. */
function notesLink(value: unknown): string | null {
  const url = textOrNull(value);
  return url && url.startsWith('https://github.com/GaryWenneker/ax/releases/') ? url : null;
}

export function updateStatusFrom(value: unknown): UpdateStatus {
  const s = fields(value);
  const ax = fields(s.ax);
  const kinds = ['server', 'stdio', 'shortLived', 'helper', 'thisAdmin'] as const;
  return {
    processes: Array.isArray(s.processes)
      ? s.processes.flatMap((item): AxProcess[] => {
          const p = fields(item);
          return typeof p.pid === 'number' && typeof p.shown === 'string'
            ? [{ pid: p.pid, kind: oneOf(p.kind, kinds, 'shortLived'), shown: p.shown }]
            : [];
        })
      : [],
    instance: text(s.instance),
    program: text(s.program),
    adminVersion: text(s.adminVersion),
    ax: typeof ax.version === 'string' ? { version: ax.version, path: text(ax.path), headless: ax.headless === true } : null,
    latest: textOrNull(s.latest),
    releaseNotes: notesLink(s.releaseNotes),
    updateAvailable: s.updateAvailable === true,
    canUpdate: s.canUpdate === true,
    blocked: textOrNull(s.blocked),
    serverIsLocal: s.serverIsLocal === true,
    remoteCommand: text(s.remoteCommand),
    remoteCommandWindows: text(s.remoteCommandWindows),
    job: jobFrom(s.job),
  };
}

/** `[major, minor, patch]` of a release; null for anything else (a pre-release too). */
export function parseRelease(version: string): [number, number, number] | null {
  const m = /^v?(\d+)\.(\d+)\.(\d+)$/.exec(version.trim());
  return m ? [Number(m[1]), Number(m[2]), Number(m[3])] : null;
}

/** True when `latest` is a newer release than `current` (`2026.10.0` > `2026.9.0`). */
export function isNewer(latest: string, current: string): boolean {
  const a = parseRelease(latest);
  const b = parseRelease((/\d+\.\d+\.\d+/.exec(current) ?? [''])[0]);
  if (!a || !b) return false;
  for (let i = 0; i < 3; i++) if (a[i] !== b[i]) return a[i]! > b[i]!;
  return false;
}

/** "a", "a and b", "a, b and c". */
function listed(parts: string[]): string {
  return parts.length < 2 ? (parts[0] ?? '') : `${parts.slice(0, -1).join(', ')} and ${parts[parts.length - 1]}`;
}

export interface Banner {
  /** "ax 2026.12.0 is available (you have 2026.11.0)" */
  headline: string;
  /** What the button updates, or why it cannot. */
  detail: string;
  /** Show the update button. */
  canUpdate: boolean;
  notes: string | null;
  /** The Ax server is on another computer and is older: update it there. */
  remote: { version: string; command: string; commandWindows: string } | null;
}

/**
 * The banner for `status`, or null when there is nothing newer (or the check
 * failed: an offline computer shows nothing). `serverVersion` is the version
 * the connected Ax server reports.
 */
export function bannerFor(status: UpdateStatus | null, serverVersion: string): Banner | null {
  if (!status || !status.latest) return null;
  const latest = status.latest;
  const local = [status.ax?.version, status.adminVersion].filter((v): v is string => !!v && isNewer(latest, v));
  const serverOld = !!serverVersion && isNewer(latest, serverVersion);
  const remoteOld = serverOld && !status.serverIsLocal;
  if (local.length === 0 && !serverOld) return null;
  const oldest = [...local, ...(serverOld ? [serverVersion] : [])].sort((a, b) => (isNewer(a, b) ? 1 : isNewer(b, a) ? -1 : 0))[0]!;
  const you = (/\d+\.\d+\.\d+/.exec(oldest) ?? [oldest])[0];
  const parts: string[] = [];
  if (status.program === 'ax admin') parts.push('ax and its AX Admin');
  else {
    if (status.ax && isNewer(latest, status.ax.version) && status.ax.headless) parts.push('ax');
    if (isNewer(latest, status.adminVersion)) parts.push('AX Admin');
  }
  if (serverOld && status.serverIsLocal) parts.push('the local Ax server');
  const detail = status.canUpdate
    ? `Updates ${listed(parts) || 'everything'} on this computer in one go and restarts what needs it.`
    : status.blocked ?? (local.length ? 'Update it where it runs.' : '');
  return {
    headline: `ax ${latest} is available (you have ${you})`,
    detail,
    canUpdate: status.canUpdate,
    notes: status.releaseNotes,
    remote: remoteOld ? { version: serverVersion, command: status.remoteCommand, commandWindows: status.remoteCommandWindows } : null,
  };
}

/** The footer badge: "Update" when there is something newer. */
export function footerBadge(status: UpdateStatus | null, serverVersion: string): string | null {
  return bannerFor(status, serverVersion) ? `${status!.latest} available` : null;
}

/** True while the page should keep asking how the update goes. */
export function jobActive(job: UpdateJob | null | undefined): boolean {
  return job?.state === 'running' || job?.state === 'restarting';
}

/**
 * What the page does after a poll during an update: keep polling, reload
 * because a new AX Admin answers, or stop.
 */
export function afterPoll(startedInstance: string, polled: UpdateStatus | null): 'wait' | 'reload' | 'stop' {
  if (!polled) return 'wait'; // AX Admin is restarting: no answer yet.
  if (startedInstance && polled.instance && polled.instance !== startedInstance) return 'reload';
  return jobActive(polled.job) ? 'wait' : 'stop';
}

/** What the person confirms before the update: which processes stop, and what happens to them. */
export interface StopPlan {
  /** Stopped, then started again with the same command line. */
  restarted: string[];
  /** Editors' and agents' MCP servers: stopped; the editor starts the new one when reloaded. */
  editors: string[];
  /** Short calls (hooks, turns): waited for, never stopped. */
  waited: string[];
}

export function stopPlan(processes: AxProcess[]): StopPlan {
  const pick = (kind: AxProcess['kind']) => processes.filter((p) => p.kind === kind).map((p) => `${p.shown} (pid ${p.pid})`);
  return { restarted: pick('server'), editors: pick('stdio'), waited: pick('shortLived') };
}
