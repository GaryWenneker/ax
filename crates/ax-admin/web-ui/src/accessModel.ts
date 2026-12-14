// What the Access sections of Settings know without React: how `ax_access`
// answers are read, and which controls a caller may use on which row.

export type RoleId = string;

export interface RoleDef {
  id: RoleId;
  label: string;
  description: string;
  /** The scopes a client of a member with this role may carry at most. */
  scopes: string[];
}

export interface AccessInfo {
  can: { team: boolean; clients: boolean; nodes: boolean };
  /** `owner`: an owner, or a connection with the admin grant, which has an owner's rights. */
  caller: { label: string; memberId: string | null; clientId: string | null; role: RoleId | null; owner: boolean };
  roles: RoleDef[];
  scopes: string[];
  clientTypes: { id: string; label: string }[];
}

export interface Member {
  id: string;
  name: string;
  email: string | null;
  /** The strongest role; it decides which scopes the member's clients may carry. */
  role: RoleId;
  roles: RoleId[];
  active: boolean;
  createdAt: string | null;
  /** An owner appointed this member to change global rules and skills. */
  globalPolicyManager: boolean;
}

export interface Client {
  id: string;
  memberId: string;
  name: string;
  type: string;
  scopes: string[];
  revoked: boolean;
  lastSeenAt: string | null;
}

export interface Token {
  id: string;
  clientId: string;
  prefix: string;
  createdAt: string | null;
  lastUsedAt: string | null;
  revoked: boolean;
}

export interface Node {
  id: string;
  name: string;
  role: string;
  endpoint: string | null;
  trust: string;
  lastSeenAt: string | null;
  lastSyncAt: string | null;
}

/** A token as it is shown once, right after it was issued. */
export interface IssuedToken {
  id: string;
  token: string;
  prefix: string;
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string => (typeof v === 'string' ? v : '');
const textOrNull = (v: unknown): string | null => (typeof v === 'string' && v ? v : null);
const texts = (v: unknown): string[] => (Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : []);
const rows = (v: unknown): Record<string, unknown>[] => (Array.isArray(v) ? v.filter(isRecord) : []);

/** Reads the answer of `ax_access` describe. `null` when it is not one. */
export function parseInfo(raw: unknown): AccessInfo | null {
  if (!isRecord(raw) || !isRecord(raw.can) || !isRecord(raw.caller)) return null;
  return {
    can: { team: raw.can.team === true, clients: raw.can.clients === true, nodes: raw.can.nodes === true },
    caller: {
      label: text(raw.caller.label),
      memberId: textOrNull(raw.caller.memberId),
      clientId: textOrNull(raw.caller.clientId),
      role: textOrNull(raw.caller.role),
      // An older server sends no `owner`; then only the owner role counts.
      owner: raw.caller.owner === true || raw.caller.role === 'owner',
    },
    roles: rows(raw.roles).filter((r) => text(r.id)).map((r) => ({ id: text(r.id), label: text(r.label) || text(r.id), description: text(r.description), scopes: texts(r.scopes) })),
    scopes: texts(raw.scopes),
    clientTypes: rows(raw.clientTypes).filter((t) => text(t.id)).map((t) => ({ id: text(t.id), label: text(t.label) || text(t.id) })),
  };
}

export function parseMembers(raw: unknown): Member[] {
  if (!isRecord(raw)) return [];
  return rows(raw.members).filter((m) => text(m.id)).map((m) => {
    const role = text(m.role);
    const roles = texts(m.roles);
    return {
      id: text(m.id),
      name: text(m.display_name) || text(m.id),
      email: textOrNull(m.email),
      role,
      roles: roles.length > 0 ? roles : role ? [role] : [],
      active: m.status === 'active',
      createdAt: textOrNull(m.created_at),
      globalPolicyManager: m.global_policy_manager === true,
    };
  });
}

export function parseClients(raw: unknown): { clients: Client[]; tokens: Token[] } {
  if (!isRecord(raw)) return { clients: [], tokens: [] };
  return {
    clients: rows(raw.clients).filter((c) => text(c.id)).map((c) => ({
      id: text(c.id),
      memberId: text(c.member_id),
      name: text(c.display_name) || text(c.id),
      type: text(c.client_type),
      scopes: texts(c.scopes),
      revoked: c.status === 'revoked',
      lastSeenAt: textOrNull(c.last_seen_at),
    })),
    tokens: rows(raw.credentials).filter((t) => text(t.id)).map((t) => ({
      id: text(t.id),
      clientId: text(t.client_id),
      prefix: text(t.token_prefix),
      createdAt: textOrNull(t.created_at),
      lastUsedAt: textOrNull(t.last_used_at),
      revoked: typeof t.revoked_at === 'string' && t.revoked_at !== '',
    })),
  };
}

export function parseNodes(raw: unknown): Node[] {
  if (!isRecord(raw)) return [];
  return rows(raw.nodes).filter((n) => text(n.id)).map((n) => ({
    id: text(n.id),
    name: text(n.display_name) || text(n.id),
    role: text(n.role),
    endpoint: textOrNull(n.endpoint),
    trust: text(n.trust_state),
    lastSeenAt: textOrNull(n.last_seen_at),
    lastSyncAt: textOrNull(n.last_sync_at),
  }));
}

/** The token of a `tokens.issue` / `tokens.rotate` answer. `null` when there is none. */
export function issuedToken(raw: unknown): IssuedToken | null {
  if (!isRecord(raw) || !isRecord(raw.credential)) return null;
  const token = text(raw.credential.token);
  return token ? { id: text(raw.credential.id), token, prefix: text(raw.credential.token_prefix) } : null;
}

/** Carried by the client of an owner or of an appointed global policy manager. */
export const GLOBAL_POLICY_SCOPE = 'admin:global-policy';

/** The scopes a client of this member may carry at most. */
export function allowedScopes(info: AccessInfo, member: Member | undefined): string[] {
  const byRole = info.roles.find((r) => r.id === member?.role)?.scopes ?? [];
  // An appointment is no role: it adds this one scope, and never to a read-only member.
  const appointed = member?.globalPolicyManager === true && member.role !== 'readonly'
    && info.scopes.includes(GLOBAL_POLICY_SCOPE) && !byRole.includes(GLOBAL_POLICY_SCOPE);
  return appointed ? [...byRole, GLOBAL_POLICY_SCOPE] : byRole;
}

const isOwner = (member: Member | undefined): boolean => member?.roles.includes('owner') === true;

/** Ownership is touched by owners and by the admin grant only: a row of an owner is locked for everyone else. */
export function mayTouch(info: AccessInfo, member: Member | undefined): boolean {
  return !isOwner(member) || info.caller.owner;
}

/** Whether this role's checkbox can be changed on this member's row. */
export function mayToggleRole(info: AccessInfo, member: Member | undefined, role: RoleId): boolean {
  return mayTouch(info, member) && (role !== 'owner' || info.caller.owner);
}

export const isSelf = (info: AccessInfo, member: Member): boolean => info.caller.memberId === member.id;
export const isOwnClient = (info: AccessInfo, clientId: string): boolean => info.caller.clientId === clientId;

/** True when no other active owner is left: this one cannot be disabled or removed. */
export function isLastOwner(members: readonly Member[], member: Member): boolean {
  return isOwner(member) && member.active && !members.some((m) => m.id !== member.id && m.active && isOwner(m));
}

/** Role ids with `role` switched on or off, in catalog order. Never empty: the last role stays. */
export function toggleRole(info: AccessInfo, current: readonly RoleId[], role: RoleId): RoleId[] {
  const next = current.includes(role) ? current.filter((r) => r !== role) : [...current, role];
  if (next.length === 0) return [...current];
  return info.roles.map((r) => r.id).filter((id) => next.includes(id));
}

export const sameSet = (a: readonly string[], b: readonly string[]): boolean => a.length === b.length && a.every((x) => b.includes(x));

/** SQLite writes UTC without a suffix; other timestamps may carry an offset. */
export function parseTime(value: string | null): number | null {
  if (!value) return null;
  const normal = value.replace(' ', 'T');
  const ms = Date.parse(/(?:Z|[+-]\d{2}:?\d{2})$/i.test(normal) ? normal : `${normal}Z`);
  return Number.isNaN(ms) ? null : ms;
}

/** "just now", "5 min ago", "3 h ago", "2 d ago", or `empty` without a time. */
export function ago(value: string | null, now: number, empty = 'never'): string {
  const at = parseTime(value);
  if (at === null) return empty;
  const minutes = Math.floor(Math.max(0, now - at) / 60_000);
  if (minutes < 1) return 'just now';
  if (minutes < 60) return `${minutes} min ago`;
  if (minutes < 60 * 24) return `${Math.floor(minutes / 60)} h ago`;
  return `${Math.floor(minutes / (60 * 24))} d ago`;
}

/** Why the Add member form cannot be sent, or `null`. */
export function memberProblem(name: string, email: string, roles: readonly RoleId[]): string | null {
  if (!name.trim()) return 'Enter a name.';
  if (name.trim().length > 100) return 'Use at most 100 characters for the name.';
  if (email.trim() && !/^[^\s@]+@[^\s@]+$/.test(email.trim())) return 'Enter an email address, or leave it empty.';
  return roles.length === 0 ? 'Choose at least one role.' : null;
}
