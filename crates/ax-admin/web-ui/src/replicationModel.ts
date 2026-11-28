// What the "This node" card of the Replication section knows without React:
// how an `ax_replication` answer reads, and what a setup form must hold
// before it is sent.

export type Role = 'primary' | 'replica';

export interface NodeSettings {
  role: Role;
  clusterId: string;
  nodeId: string;
  projectId: string;
  primaryUrl: string | null;
  port: number;
  advertise: string | null;
  enabled: boolean;
}

export interface NodeStatus {
  /** `null` when replication is not set up for this project. */
  settings: NodeSettings | null;
  running: boolean;
  /** Replicas seen by this Primary in the last two minutes. */
  activeReplicas: number;
  /** What the last sync of a replica reported, e.g. `unchanged` or `failed`. */
  sync: string | null;
  reviewRequired: boolean;
  syncFailed: boolean;
  /** Why the service or its credential cannot be reached, in the server's words. */
  problem: string | null;
  counts: { memories: number; rules: number; skills: number };
  can: { credential: boolean; replica: boolean };
}

export interface Interface {
  name: string;
  address: string;
  loopback: boolean;
}

export interface Candidate {
  nodeId: string;
  clusterId: string;
  url: string;
  projectIds: string[];
}

export interface PrimaryForm {
  /** '' means this computer only. */
  address: string;
  port: string;
  clusterId: string;
  projectId: string;
}

export interface ReplicaForm {
  primaryUrl: string;
  token: string;
  port: string;
  clusterId: string;
  projectId: string;
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string => (typeof v === 'string' ? v : '');
const textOrNull = (v: unknown): string | null => (typeof v === 'string' && v ? v : null);
const count = (v: unknown): number => (typeof v === 'number' && Number.isFinite(v) && v >= 0 ? Math.floor(v) : 0);

/** Reads an `ax_replication` status answer. `null` when it is not one. */
export function parseStatus(raw: unknown): NodeStatus | null {
  if (!isRecord(raw) || typeof raw.running !== 'boolean' || !('settings' in raw)) return null;
  const saved = raw.settings;
  let settings: NodeSettings | null = null;
  if (isRecord(saved)) {
    const role = saved.role === 'primary' || saved.role === 'replica' ? saved.role : null;
    if (!role) return null;
    settings = {
      role,
      clusterId: text(saved.cluster_id),
      nodeId: text(saved.node_id),
      projectId: text(saved.project_id),
      primaryUrl: textOrNull(saved.primary_url),
      port: count(saved.port),
      advertise: textOrNull(saved.advertise),
      enabled: saved.enabled !== false,
    };
  } else if (saved !== null) {
    return null;
  }
  const safety = isRecord(raw.safety) ? raw.safety : {};
  const can = isRecord(raw.can) ? raw.can : {};
  return {
    settings,
    running: raw.running,
    activeReplicas: count(raw.active_replicas),
    sync: isRecord(raw.sync) ? textOrNull(raw.sync.status) : null,
    reviewRequired: safety.review_required === true,
    syncFailed: safety.sync_failed === true,
    problem: textOrNull(raw.runtime_error),
    counts: { memories: count(safety.memories), rules: count(safety.rules), skills: count(safety.skills) },
    can: { credential: can.credential === true, replica: can.replica === true },
  };
}

export function parseInterfaces(raw: unknown): Interface[] {
  if (!isRecord(raw) || !Array.isArray(raw.interfaces)) return [];
  return raw.interfaces.filter(isRecord).filter((i) => text(i.address)).map((i) => ({ name: text(i.name) || text(i.address), address: text(i.address), loopback: i.loopback === true }));
}

/** Primaries from a `discover` answer. Other roles and unusable rows are dropped. */
export function parseCandidates(raw: unknown): Candidate[] {
  const found = isRecord(raw) && isRecord(raw.found) ? raw.found.candidates : null;
  if (!Array.isArray(found)) return [];
  return found.filter(isRecord).filter((c) => c.role === 'primary' && text(c.advertised_url)).map((c) => ({
    nodeId: text(c.node_id),
    clusterId: text(c.cluster_id),
    url: text(c.advertised_url),
    projectIds: Array.isArray(c.project_ids) ? c.project_ids.filter((p): p is string => typeof p === 'string') : [],
  }));
}

/** The credential in a `credential` answer or in the answer that created a Primary. */
export function shownCredential(raw: unknown): string | null {
  if (!isRecord(raw) || !isRecord(raw.credential)) return null;
  return textOrNull(raw.credential.token);
}

/** True when a new Primary's credential exists but this connection may not see it. */
export function credentialWithheld(raw: unknown): boolean {
  return isRecord(raw) && raw.credential_withheld === true;
}

const ID = /^[A-Za-z0-9_-]{1,64}$/;

/** '' picks a free port; otherwise 1024 to 65535. */
function portProblem(port: string): string | null {
  const trimmed = port.trim();
  if (!trimmed) return null;
  if (!/^\d+$/.test(trimmed)) return 'Enter a port number, or leave it empty for a free port.';
  const value = Number(trimmed);
  return value >= 1024 && value <= 65535 ? null : 'Use a port from 1024 to 65535.';
}

function idProblem(value: string, what: string): string | null {
  const trimmed = value.trim();
  return !trimmed || ID.test(trimmed) ? null : `Use letters, digits, - and _ for the ${what}.`;
}

export function primaryProblem(form: PrimaryForm): string | null {
  // Other nodes are told one fixed address, so it needs a fixed port.
  if (form.address && !form.port.trim()) return 'Enter a port: other nodes connect to this address.';
  return portProblem(form.port) ?? idProblem(form.clusterId, 'cluster') ?? idProblem(form.projectId, 'project');
}

export function replicaProblem(form: ReplicaForm): string | null {
  const url = form.primaryUrl.trim();
  if (!url) return 'Enter the address of the Primary.';
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return 'Enter the address of the Primary as a URL, such as https://ax.example.com.';
  }
  if (parsed.protocol !== 'https:' && parsed.protocol !== 'http:') return 'Enter the address of the Primary as a URL, such as https://ax.example.com.';
  if (parsed.username || parsed.password) return 'Leave user name and password out of the address.';
  const token = form.token.trim();
  if (!token) return 'Enter the replication credential of the Primary.';
  if (token.length < 32) return 'The credential is at least 32 characters. Copy it in full from the Primary.';
  return portProblem(form.port) ?? idProblem(form.clusterId, 'cluster') ?? idProblem(form.projectId, 'project');
}

const optional = (name: string, value: string): Record<string, string> => (value.trim() ? { [name]: value.trim() } : {});
const port = (value: string): number => (value.trim() ? Number(value.trim()) : 0);
const bracketed = (address: string): string => (address.includes(':') ? `[${address}]` : address);

/** The arguments of `start` for a Primary. Only what was filled in is sent. */
export function primaryArguments(form: PrimaryForm): Record<string, unknown> {
  return {
    action: 'start',
    role: 'primary',
    port: port(form.port),
    ...(form.address ? { advertise: `http://${bracketed(form.address)}:${port(form.port)}` } : {}),
    ...optional('cluster_id', form.clusterId),
    ...optional('project_id', form.projectId),
  };
}

export function replicaArguments(form: ReplicaForm): Record<string, unknown> {
  return {
    action: 'start',
    role: 'replica',
    primary_url: form.primaryUrl.trim(),
    token: form.token.trim(),
    port: port(form.port),
    ...optional('cluster_id', form.clusterId),
    ...optional('project_id', form.projectId),
  };
}

/** One line about the state of the node, for the card and its badge. */
export function stateOf(status: NodeStatus): { label: string; tone: 'ok' | 'warn' | 'danger'; icon: string } {
  if (!status.settings) return { label: 'not set up', tone: 'warn', icon: 'circle-slash' };
  if (status.problem) return { label: 'needs attention', tone: 'danger', icon: 'error' };
  if (!status.running) return { label: 'stopped', tone: 'warn', icon: 'debug-pause' };
  if (status.syncFailed) return { label: 'sync failed', tone: 'danger', icon: 'error' };
  if (status.reviewRequired) return { label: 'review needed', tone: 'warn', icon: 'warning' };
  return { label: 'running', tone: 'ok', icon: 'pass' };
}

/** Where other nodes reach this node, or that only this computer can. */
export function reach(settings: NodeSettings): string {
  if (settings.role === 'replica') return settings.primaryUrl ? `Follows ${settings.primaryUrl}` : 'Follows a Primary';
  return settings.advertise ? `Reachable at ${settings.advertise}` : `This computer only, port ${settings.port}`;
}
