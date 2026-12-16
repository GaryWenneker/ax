// What the Admin log page knows without React (P13 decision 9): AX
// administrative actions of this project from `ax_admin` `log`, apart from the
// operational Call log and from the orchestration audit trail. A row is read
// for its action and subject only: the stored details (setting keys, job and
// dataset ids) are never shown, and no argument of the call ever is. The log
// is paged by `before` (the `next` of the previous page) and filtered by the
// two filters the server takes, `subjectType` and `event` (P13-R04).

/** The tool the Admin log and Governance pages read. */
export const ADMIN_TOOL = 'ax_admin';

/** The arguments of the first page of the log. */
export const ADMIN_LOG_ARGS: Readonly<Record<string, unknown>> = { action: 'log' };

/** Rows per page: the server's default (`AUDIT_LIST_DEFAULT`); it allows up to 200. */
export const ADMIN_LOG_LIMIT = 50;

/** The subject types the remote server writes for admin actions (P13-R04 `row_subjects`). */
export const ADMIN_LOG_SUBJECTS: readonly { id: string; label: string }[] = [
  { id: 'settings', label: 'Settings' },
  { id: 'seeding', label: 'Seeding' },
  { id: 'learned_memory', label: 'Learned memory' },
  { id: 'admin', label: 'Admin views' },
  { id: 'answer', label: 'Answer backend' },
];

/** The filters of the log, as the page holds them. Empty text is no filter. */
export interface AdminLogFilter {
  subjectType: string;
  event: string;
}

export const NO_ADMIN_LOG_FILTER: AdminLogFilter = { subjectType: '', event: '' };

/** One row of the log: what was done, to what, by whom and when. Never an argument. */
export interface AdminLogRow {
  /** The row id, as text (the table key). */
  id: string;
  /** When it was written, as the server stores it; empty when unknown. */
  at: string;
  /** The event, `<subject>.<action>` (`settings.set`, `seeding.denied`). */
  event: string;
  /** The action name alone (`set`, `apply`, `train_cancel`); `denied` rows name the refused action. */
  action: string;
  /** The subject type (`settings`, `seeding`, `learned_memory`, `admin`). */
  subjectType: string;
  /** The subject id (the project). */
  subject: string;
  /** The member, client or principal that acted; empty when unknown. */
  who: string;
  /** True for a refused admin call. */
  denied: boolean;
}

export interface AdminLogPage {
  rows: AdminLogRow[];
  /** The `before` of the next (older) page, or null on the last page. */
  next: number | null;
  /** The server's line about the page. */
  text: string;
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string => (typeof v === 'string' ? v : '');
/** A name as the server stores it: 1 to 64 of letters, digits, '.', '_', '-' or ':'. Any other text is not shown. */
const idLike = (v: unknown): string => (typeof v === 'string' && /^[A-Za-z0-9_:-][A-Za-z0-9._:-]{0,63}$/.test(v) ? v : '');
const cursor = (v: unknown): number | null => (typeof v === 'number' && Number.isInteger(v) && v >= 1 ? v : null);

/**
 * One row of the answer. Only the top-level fields and the action name are
 * read; every other detail stays unread.
 */
export function adminLogRow(raw: unknown): AdminLogRow | null {
  if (!isRecord(raw)) return null;
  const id = typeof raw.id === 'number' && Number.isFinite(raw.id) ? String(raw.id) : idLike(raw.id);
  const event = idLike(raw.event);
  if (!id || !event) return null;
  const dot = event.indexOf('.');
  const subjectType = idLike(raw.subjectType) || (dot > 0 ? event.slice(0, dot) : '');
  const suffix = dot > 0 ? event.slice(dot + 1) : event;
  const denied = suffix === 'denied';
  const details = isRecord(raw.details) ? raw.details : {};
  // The refused action is named in details; any other row's action is the event's own suffix.
  const action = denied ? idLike(details.action) || 'unknown' : suffix;
  return {
    id,
    at: text(raw.at),
    event,
    action,
    subjectType,
    subject: idLike(raw.subject),
    who: idLike(raw.actorMember) || idLike(raw.actorClient) || idLike(details.actor),
    denied,
  };
}

/** The page of an answer of `ax_admin` `log`, or null when it is not one (an older server, an error). */
export function adminLogPageFrom(raw: unknown): AdminLogPage | null {
  if (!isRecord(raw) || !Array.isArray(raw.rows)) return null;
  const rows = raw.rows.map(adminLogRow).filter((row): row is AdminLogRow => row !== null);
  return { rows, next: cursor(raw.next), text: text(raw.text) };
}

/** Why a filter cannot be sent, or null: the server takes lowercase names only. */
export function adminLogFilterProblem(filter: AdminLogFilter): string | null {
  const event = filter.event.trim();
  if (event && !/^[a-z0-9_:-][a-z0-9._:-]{0,63}$/.test(event)) {
    return 'An event is a lowercase name such as settings.set or seeding.denied.';
  }
  if (filter.subjectType && !ADMIN_LOG_SUBJECTS.some((s) => s.id === filter.subjectType)) {
    return 'Choose a subject from the list.';
  }
  return null;
}

/**
 * The arguments of one page: the filters the server supports and, for an
 * older page, `before` (the `next` of the page before it).
 */
export function adminLogArgs(filter: AdminLogFilter, before: number | null): Record<string, unknown> {
  const event = filter.event.trim();
  return {
    ...ADMIN_LOG_ARGS,
    limit: ADMIN_LOG_LIMIT,
    ...(filter.subjectType ? { subjectType: filter.subjectType } : {}),
    ...(event ? { event } : {}),
    ...(before === null ? {} : { before }),
  };
}

/** The label of a subject type. */
export function subjectLabel(subjectType: string): string {
  return ADMIN_LOG_SUBJECTS.find((s) => s.id === subjectType)?.label ?? subjectType.replace(/_/g, ' ');
}
