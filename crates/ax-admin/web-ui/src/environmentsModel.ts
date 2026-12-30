// What the Environments page shows for each local ax, without React.
import type { EnvironmentList, EnvStatus, InitDue, InitRequest, LocalEnvironment } from './api';

/** `3 d 4 h`, `2 h 5 min`, `4 min`, `12 s`. */
export function uptime(secs: number | null): string {
  if (secs === null || secs < 0) return '—';
  const d = Math.floor(secs / 86400);
  const h = Math.floor((secs % 86400) / 3600);
  const m = Math.floor((secs % 3600) / 60);
  if (d > 0) return `${d} d ${h} h`;
  if (h > 0) return `${h} h ${m} min`;
  if (m > 0) return `${m} min`;
  return `${secs} s`;
}

export type Tone = 'ok' | 'warn' | 'danger' | 'muted' | 'info';

/** The status badge of a row. */
export function stateBadge(s: EnvStatus): { label: string; tone: Tone; icon: string } {
  switch (s.state) {
    case 'running': return { label: 'Running', tone: 'ok', icon: 'pass' };
    case 'unhealthy': return { label: 'Not healthy', tone: 'warn', icon: 'warning' };
    case 'other': return { label: 'Port in use', tone: 'danger', icon: 'error' };
    default: return { label: 'Stopped', tone: 'muted', icon: 'circle-slash' };
  }
}

/** `200`, `503`, or the reason there was no answer. */
export function healthText(s: EnvStatus): string {
  if (s.health !== null) return String(s.health);
  return s.healthError ?? '—';
}

/** Which buttons a row offers. A managed ax is controlled by its manager only. */
export function actionsFor(e: LocalEnvironment): { start: boolean; stop: boolean; restart: boolean; managed: boolean } {
  const managed = e.status.managed !== null;
  const saved = e.id !== null;
  const listening = e.status.pid !== null || e.status.state === 'running' || e.status.state === 'unhealthy';
  const ours = e.status.state !== 'other';
  return {
    start: saved && !listening && e.status.state === 'stopped',
    stop: saved && !managed && listening && ours,
    restart: saved && !managed && listening && ours,
    managed,
  };
}

/** How the page can switch AX Admin to this environment. */
export function connectTarget(e: LocalEnvironment): { kind: 'active' } | { kind: 'use'; id: string } | { kind: 'add'; url: string } | { kind: 'none' } {
  if (e.connections.some((c) => c.active)) return { kind: 'active' };
  const saved = e.connections[0];
  if (saved) return { kind: 'use', id: saved.id };
  const project = e.projects[0];
  if (project && e.status.state === 'running') return { kind: 'add', url: project.url };
  return { kind: 'none' };
}

/** The saved environments first by name, then the others by port. */
export function ordered(list: readonly LocalEnvironment[]): LocalEnvironment[] {
  return [...list].sort((a, b) => Number(a.id === null) - Number(b.id === null) || a.name.localeCompare(b.name) || a.port - b.port);
}

/** The port of a loopback address, or null for another computer. */
export function localPort(url: string): number | null {
  try {
    const u = new URL(url);
    if (!['127.0.0.1', 'localhost', '[::1]', '::1'].includes(u.hostname)) return null;
    const port = Number(u.port || (u.protocol === 'https:' ? 443 : 80));
    return Number.isInteger(port) ? port : null;
  } catch {
    return null;
  }
}

/** The saved environment a connection points at: linked to it, else on its port. */
export function environmentFor(list: EnvironmentList | null, connection: { id: string; url: string } | null): LocalEnvironment | null {
  if (!list || !connection) return null;
  const all = [...list.environments, ...list.found];
  const linked = all.find((e) => e.connections.some((c) => c.id === connection.id));
  if (linked?.id) return linked;
  const port = localPort(connection.url);
  if (port === null) return linked ?? null;
  // A saved environment on the port first; else the ax that announces itself there (not in the list yet),
  // so a running ax is never shown as stopped because it was not added to Environments.
  return all.find((e) => e.id && e.port === port) ?? linked ?? all.find((e) => e.port === port) ?? null;
}


/** The projects the installed ax asks an `ax init` for: one per folder, saved ones first. */
export function dueProjects(list: EnvironmentList | null): (LocalEnvironment & { folder: string; initDue: InitDue })[] {
  const seen = new Set<string>();
  return ordered([...(list?.environments ?? []), ...(list?.found ?? [])]).flatMap((e) => {
    if (!e.initDue || !e.folder || seen.has(e.folder)) return [];
    seen.add(e.folder);
    return [{ ...e, folder: e.folder, initDue: e.initDue }];
  });
}

/** Which version last ran `ax init` in a project, in one phrase. */
export function dueText(due: InitDue): string {
  return due.last ? `last initialized with ${due.last}` : 'no version recorded yet';
}

/** Re-run `ax init` as it is: the mode, rules, skills, git hooks and serving configuration stay what the project has. */
export function dueRequest(folder: string): InitRequest {
  return { folder, profile: 'existing', workspace: false, ides: null, rerun: true, servePort: null, statusline: false };
}

/** One plain sentence for a row that does not run as it should; null for a running one. */
export function stateSentence(e: LocalEnvironment): string | null {
  const s = e.status;
  switch (s.state) {
    case 'running': return null;
    case 'unhealthy': return `It listens on port ${e.port}, but its health check answered ${healthText(s)}.`;
    case 'other': return `Another program holds port ${e.port}.`;
    default:
      if (e.id && e.folderExists && !e.initialized) return 'Not running. Initialize the folder first; then it can start.';
      return e.id
      ? `Not running. Start it to serve port ${e.port}.`
      : `Not running. It announced itself earlier, but nothing answers on port ${e.port} now.`;
  }
}

/** The facts of a process that runs, as label and value; empty when nothing runs. */
export function metaOf(s: EnvStatus): { label: string; value: string }[] {
  if (s.state === 'stopped') return [];
  const meta: { label: string; value: string }[] = [];
  if (s.pid !== null) meta.push({ label: 'PID', value: String(s.pid) });
  if (s.version) meta.push({ label: 'Version', value: s.version });
  if (s.uptimeSecs !== null) meta.push({ label: 'Up', value: uptime(s.uptimeSecs) });
  meta.push({ label: 'Health', value: healthText(s) });
  return meta;
}

/** The rows that run (or hold their port) and, apart, the stopped ones, each in their order. */
export function splitStopped<T extends { status: EnvStatus }>(list: readonly T[]): { live: T[]; stopped: T[] } {
  return { live: list.filter((e) => e.status.state !== 'stopped'), stopped: list.filter((e) => e.status.state === 'stopped') };
}

/**
 * The label of the button that switches AX Admin to an environment. With a saved connection it
 * switches at once; without one it opens the connection form for the API key first (the ellipsis).
 */
export function useLabel(target: ReturnType<typeof connectTarget>): string | null {
  if (target.kind === 'use') return 'Use in AX Admin';
  if (target.kind === 'add') return 'Use in AX Admin…';
  return null;
}
