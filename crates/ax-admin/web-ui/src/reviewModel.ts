// What the Review section of Settings knows without React: how the answers of
// `ax_policy_review` read, and what a decision sends and asks.

export type ReviewKind = 'rule' | 'skill';
export type Effect = 'new' | 'duplicate' | 'replacement' | 'unknown';

export interface ReviewRow {
  kind: ReviewKind;
  id: string;
  scope: string;
  /** Where the item came from. */
  origin: string;
  /** What approving would do. */
  effect: Effect;
  /** The fields that differ from the active version. */
  changedFields: string[];
}

export interface ReviewItem extends ReviewRow {
  /** The received text. */
  incoming: string;
  /** The active text, or `null` when nothing with this name is active. */
  current: string | null;
}

export interface Question {
  title: string;
  message: string;
  confirm: string;
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string => (typeof v === 'string' ? v : '');
const EFFECTS: readonly string[] = ['new', 'duplicate', 'replacement'];

function parseRow(raw: unknown): ReviewRow | null {
  if (!isRecord(raw) || !text(raw.id) || (raw.kind !== 'rule' && raw.kind !== 'skill')) return null;
  return {
    kind: raw.kind,
    id: text(raw.id),
    scope: text(raw.scope),
    origin: text(raw.origin),
    effect: EFFECTS.includes(text(raw.effect)) ? (raw.effect as Effect) : 'unknown',
    changedFields: Array.isArray(raw.changedFields) ? raw.changedFields.filter((f): f is string => typeof f === 'string') : [],
  };
}

/** Reads the queue: rules first, then skills, each by id. `null` when it is not one. */
export function parseQueue(raw: unknown): ReviewRow[] | null {
  if (!isRecord(raw) || !Array.isArray(raw.items)) return null;
  return raw.items
    .map(parseRow)
    .filter((row): row is ReviewRow => row !== null)
    .sort((a, b) => a.kind.localeCompare(b.kind) || a.id.localeCompare(b.id));
}

/** Reads one item with both texts. `null` without the received text. */
export function parseItem(raw: unknown): ReviewItem | null {
  const row = parseRow(raw);
  if (!row || !isRecord(raw) || typeof raw.incomingContent !== 'string') return null;
  return { ...row, incoming: raw.incomingContent, current: typeof raw.currentContent === 'string' ? raw.currentContent : null };
}

export function effectLabel(effect: Effect): { label: string; tone: 'info' | 'warn' | undefined; about: string } {
  switch (effect) {
    case 'new':
      return { label: 'new', tone: 'info', about: 'Nothing with this name is active yet.' };
    case 'replacement':
      return { label: 'replaces the active one', tone: 'warn', about: 'Approving replaces the version agents receive now.' };
    case 'duplicate':
      return { label: 'same as active', tone: undefined, about: 'The active version already says exactly this.' };
    default:
      return { label: 'unknown effect', tone: 'warn', about: 'Read both versions before deciding.' };
  }
}

export function queueSummary(rows: readonly ReviewRow[]): string {
  if (rows.length === 0) return 'Nothing waits for review.';
  return rows.length === 1 ? '1 item waits for review.' : `${rows.length} items wait for review.`;
}

/** The call that approves `item`, with the texts that were shown. */
export function approveArgs(item: ReviewItem): Record<string, string> {
  return {
    action: 'approve',
    id: item.id,
    kind: item.kind,
    expected_incoming: item.incoming,
    ...(item.current === null ? {} : { expected_current: item.current }),
  };
}

export function rejectArgs(item: ReviewItem): Record<string, string> {
  return { action: 'reject', id: item.id, kind: item.kind, expected_incoming: item.incoming };
}

export function approveAsk(environment: string, item: ReviewItem): Question {
  const message = item.effect === 'duplicate'
    ? 'The active version already says exactly this; approving only clears it from the queue.'
    : item.current === null
      ? `It becomes active: every agent of ${environment} receives it from now on.`
      : `It replaces the active version: every agent of ${environment} receives the new text from now on.`;
  return { title: `Approve the ${item.kind} ${item.id}?`, message, confirm: 'Approve' };
}

export function rejectAsk(environment: string, item: ReviewItem): Question {
  return {
    title: `Reject the ${item.kind} ${item.id}?`,
    message: `The received version is removed from the queue of ${environment}. ${item.current === null ? 'Nothing becomes active.' : 'The active version stays as it is.'}`,
    confirm: 'Reject',
  };
}

export interface InvalidRow {
  kind: string;
  id: string;
  /** Why the staged file is not a valid rule or skill. */
  error: string;
}

/** The staged files the server could not read as a rule or skill. Never `null`: none is an empty list. */
export function parseInvalid(raw: unknown): InvalidRow[] {
  if (!isRecord(raw) || !Array.isArray(raw.invalid)) return [];
  return raw.invalid
    .filter(isRecord)
    .filter((row) => text(row.id))
    .map((row) => ({ kind: text(row.kind), id: text(row.id), error: text(row.error) || 'The server gave no reason.' }));
}

