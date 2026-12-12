// What the Environments page shows for each local ax, without React.
import type { EnvironmentList, EnvStatus, LocalEnvironment } from './api';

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
  const linked = all.find((e) => e.id && e.connections.some((c) => c.id === connection.id));
  if (linked) return linked;
  const port = localPort(connection.url);
  return port === null ? null : all.find((e) => e.id && e.port === port) ?? null;
}

