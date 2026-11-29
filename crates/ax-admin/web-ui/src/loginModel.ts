// What the Sign-ins section of Settings knows without React: how an
// `ax_login` answer reads and what is asked before something is revoked.

export interface LoginSession {
  id: string;
  memberId: string;
  /** The member's name, or the id when no name is known. */
  member: string;
  /** Seconds since 1970. */
  lastSeen: number;
  expires: number;
}

export interface Passkey {
  id: string;
  memberId: string;
  member: string;
  label: string;
  created: string;
}

export interface LoginMember {
  id: string;
  name: string;
  sessions: number;
}

export interface Login {
  /** The Command Center asks people to sign in. */
  enabled: boolean;
  sessions: LoginSession[];
  passkeys: Passkey[];
  /** The members that have a session, by name. */
  members: LoginMember[];
}

export interface Question {
  title: string;
  message: string;
  confirm: string;
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string => (typeof v === 'string' ? v : '');
const seconds = (v: unknown): number => (typeof v === 'number' && Number.isFinite(v) ? v : 0);
const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** Reads a `status` answer. `null` when it is not one. */
export function parseLogin(raw: unknown): Login | null {
  if (!isRecord(raw) || !Array.isArray(raw.sessions)) return null;
  const sessions = raw.sessions
    .filter(isRecord)
    .filter((s) => text(s.id))
    .map((s) => ({ id: text(s.id), memberId: text(s.member_id), member: text(s.member) || text(s.member_id), lastSeen: seconds(s.last_seen_at), expires: seconds(s.expires_at) }))
    .sort((a, b) => a.member.localeCompare(b.member) || b.lastSeen - a.lastSeen);
  const passkeys = (Array.isArray(raw.passkeys) ? raw.passkeys : [])
    .filter(isRecord)
    .filter((p) => text(p.id))
    .map((p) => ({ id: text(p.id), memberId: text(p.member_id), member: text(p.member) || text(p.member_id), label: text(p.label) || 'Unnamed passkey', created: text(p.created_at) }));
  const members = new Map<string, LoginMember>();
  for (const session of sessions) {
    const member = members.get(session.memberId) ?? { id: session.memberId, name: session.member, sessions: 0 };
    member.sessions += 1;
    members.set(session.memberId, member);
  }
  return { enabled: raw.enabled === true, sessions, passkeys, members: [...members.values()].sort((a, b) => a.name.localeCompare(b.name)) };
}

export function loginSummary(login: Login): string {
  const off = login.enabled ? '' : 'The Command Center login is switched off. ';
  if (login.sessions.length === 0) return `${off}Nobody is signed in.`;
  return `${off}${plural(login.sessions.length, 'active session', 'active sessions')} of ${plural(login.members.length, 'member', 'members')}, ${plural(login.passkeys.length, 'passkey', 'passkeys')}.`;
}

/** How long ago a session was last used, from seconds since 1970. */
export function seen(lastSeen: number, now: number): string {
  if (lastSeen <= 0) return 'unknown';
  const minutes = Math.floor(Math.max(0, now / 1000 - lastSeen) / 60);
  if (minutes < 1) return 'just now';
  if (minutes < 60) return `${plural(minutes, 'minute', 'minutes')} ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${plural(hours, 'hour', 'hours')} ago`;
  return `${plural(Math.floor(hours / 24), 'day', 'days')} ago`;
}

export function sessionAsk(session: LoginSession): Question {
  return { title: `End this session of ${session.member}?`, message: `That browser is signed out of the Command Center at once. Other sessions of ${session.member} stay.`, confirm: 'End session' };
}

export function memberAsk(member: LoginMember): Question {
  return {
    title: `Sign ${member.name} out everywhere?`,
    message: member.sessions === 1 ? `The one session of ${member.name} in the Command Center ends at once.` : `All ${member.sessions} sessions of ${member.name} in the Command Center end at once.`,
    confirm: 'Sign out everywhere',
  };
}

export function passkeyAsk(passkey: Passkey): Question {
  return {
    title: `Remove the passkey ${passkey.label}?`,
    message: `${passkey.member} can no longer sign in to the Command Center with it. A new passkey can only be added in the Command Center itself.`,
    confirm: 'Remove passkey',
  };
}
