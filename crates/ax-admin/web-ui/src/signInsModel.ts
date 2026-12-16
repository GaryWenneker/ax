// What the Sign-ins section of Settings knows without React: how an
// `ax_sign_ins` answer reads, which decisions a row allows and what each
// decision asks the person first.

export type SignInStatus = 'pending' | 'approved' | 'delivered' | 'denied' | 'expired' | 'revoked' | 'unknown';
export type Decision = 'approve' | 'deny' | 'revoke' | 'remove';

export interface SignIn {
  id: string;
  /** The name the connecting program gave itself. Not verified by the server. */
  client: string;
  /** What the sign-in asks for, in words. */
  access: string;
  status: SignInStatus;
  /** Unix seconds. */
  expires: number;
  /** Where the browser is sent after approval. */
  redirect: string;
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string => (typeof v === 'string' ? v : '');
const STATES: readonly string[] = ['pending', 'approved', 'delivered', 'denied', 'expired'];
const ORDER: Record<SignInStatus, number> = { pending: 0, approved: 1, delivered: 1, denied: 2, revoked: 2, expired: 3, unknown: 4 };

/** The scopes of a sign-in, in words. An unknown scope is shown as it is. */
export function accessOf(scope: string): string {
  const scopes = scope.split(/\s+/).filter(Boolean);
  if (scopes.length === 0) return 'Nothing';
  const known = scopes.every((s) => s === 'ax:context' || s === 'ax:write');
  if (!known) return scopes.join(' ');
  return scopes.includes('ax:write') ? 'Read & write' : 'Read';
}

/** Reads the answer into rows: waiting first, then newest expiry first. `null` when it is not one. */
export function parseSignIns(raw: unknown): SignIn[] | null {
  if (!isRecord(raw) || !Array.isArray(raw.requests)) return null;
  return raw.requests
    .filter(isRecord)
    .filter((r) => text(r.id))
    .map((r): SignIn => {
      const state = text(r.status);
      // A revoked sign-in gives no access, whatever state it reached before.
      const status: SignInStatus = r.revoked === true ? 'revoked' : STATES.includes(state) ? (state as SignInStatus) : 'unknown';
      return {
        id: text(r.id),
        client: text(r.clientName) || 'Unnamed client',
        access: accessOf(text(r.scope)),
        status,
        expires: typeof r.expires === 'number' && Number.isFinite(r.expires) ? r.expires : 0,
        redirect: text(r.redirectUri),
      };
    })
    .sort((a, b) => ORDER[a.status] - ORDER[b.status] || b.expires - a.expires || a.id.localeCompare(b.id));
}

/** The address a client signs in at, from the answer. Empty when the server does not say. */
export function signInUrlOf(raw: unknown): string {
  return isRecord(raw) ? text(raw.signInUrl) : '';
}

const originOf = (url: string): string => {
  try {
    return new URL(url).origin;
  } catch {
    return '';
  }
};

/**
 * Why the list can stay empty: sign-ins start at `signInUrl`, and this
 * connection reaches the server at another address. `null` when both are the
 * same address or one of them is unknown.
 */
export function otherAddressNote(signInUrl: string, connectionUrl: string): string | null {
  const [signIn, connected] = [originOf(signInUrl), originOf(connectionUrl)];
  if (!signIn || !connected || signIn === connected) return null;
  return `A browser sign-in starts at ${signInUrl}, the public address in the configuration of this server. ax-admin reaches the server at ${connected}, and a client that connects there cannot sign in with a browser. If ${signIn} does not lead to this server, no sign-in arrives in this list: give the client an API key, or set public_url to the HTTPS address of this server.`;
}

/** The decisions a row allows, in button order. */
export function decisionsFor(row: SignIn): Decision[] {
  switch (row.status) {
    case 'pending': return ['approve', 'deny'];
    case 'approved':
    case 'delivered': return ['revoke'];
    case 'denied':
    case 'expired':
    case 'revoked': return ['remove'];
    default: return [];
  }
}

export const STATUS_LABEL: Record<SignInStatus, string> = {
  pending: 'waiting',
  approved: 'approved',
  delivered: 'in use',
  denied: 'denied',
  expired: 'expired',
  revoked: 'revoked',
  unknown: 'unknown',
};

export const DECISION_LABEL: Record<Decision, string> = { approve: 'Approve', deny: 'Deny', revoke: 'Revoke', remove: 'Remove' };

/** What a decision asks before it is made. Deny and remove need no question. */
export function decisionAsk(row: SignIn, decision: Decision, environment: string): { title: string; message: string; label: string } | null {
  if (decision === 'approve') {
    return {
      title: `Approve the sign-in of ${row.client}?`,
      message: `Only approve when the person who is signing in reads you this request ID from their browser: ${row.id}. They get ${row.access.toLowerCase()} access to ${environment}. The name "${row.client}" is what the program calls itself; the server does not check it.`,
      label: 'Approve sign-in',
    };
  }
  if (decision === 'revoke') {
    return {
      title: `Revoke the sign-in of ${row.client}?`,
      message: `${row.client} is refused by ${environment} from its next request and has to sign in again.`,
      label: 'Revoke sign-in',
    };
  }
  return null;
}

export function signInsSummary(rows: readonly SignIn[]): string {
  if (rows.length === 0) return 'Nobody has signed in with a browser yet.';
  const waiting = rows.filter((row) => row.status === 'pending').length;
  const total = `${rows.length} sign-in${rows.length === 1 ? '' : 's'}`;
  return waiting === 0 ? `${total}, none waiting.` : `${total}, ${waiting} waiting for a decision.`;
}

/** "in 4 min", "2 h ago": when a sign-in expires or expired, from `now` (ms). */
export function expiryText(expires: number, now: number): string {
  if (!expires) return '';
  const seconds = Math.round(expires - now / 1000);
  const past = seconds < 0;
  const size = Math.abs(seconds);
  const amount = size < 90 ? `${size} s` : size < 5400 ? `${Math.round(size / 60)} min` : size < 129600 ? `${Math.round(size / 3600)} h` : `${Math.round(size / 86400)} d`;
  return past ? `${amount} ago` : `in ${amount}`;
}
