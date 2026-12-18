// The agent bridge (`ax_bridge_admin`) as the Agent bridge page shows it.
// Every field is checked on its own: what the server did not send is null or
// empty, never invented. Approvals and task moves are the user's: only those
// written here (origin local) count; one that travelled from another machine
// is shown, marked as not local.

type Fields = Record<string, unknown>;
const fields = (v: unknown): Fields => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Fields) : {});
const text = (v: unknown): string | null => (typeof v === 'string' && v !== '' ? v : null);
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
const list = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const strings = (v: unknown): string[] => list(v).filter((s): s is string => typeof s === 'string');

/** The states a task can be moved to (validate.rs MOVE_STATES). */
export const MOVE_STATES = ['requested', 'accepted', 'in-progress', 'done', 'cancelled'] as const;
export type MoveState = (typeof MOVE_STATES)[number];

export interface SessionRef {
  agent: string;
  sessionId: string;
  projectRoot: string | null;
}

export interface Thread {
  threadId: string;
  title: string;
  messages: number;
  participants: string[];
  lastSeq: number | null;
  updatedAt: string | null;
  lastType: string | null;
  sessions: SessionRef[];
}

export interface DurableLink {
  agent: string;
  sessionId: string;
  durableTask: string;
  state: string;
}

export interface Task {
  taskId: string;
  title: string;
  state: string;
  /** "needed", "not needed", "granted", "denied", or "granted (remote)" and the like. */
  approval: string;
  /** The decision shown is the user's word on this machine. */
  approvalCounts: boolean | null;
  approvalBy: string | null;
  approvalAt: string | null;
  approvalOrigin: string | null;
  requester: string | null;
  assignee: string | null;
  autonomy: string | null;
  requestId: string | null;
  threadId: string | null;
  updatedAt: string | null;
  durable: DurableLink[];
}

export interface Finding {
  findingId: string;
  title: string;
  severity: string | null;
  state: string;
  version: string | null;
  pullRequest: string | null;
  reportedBy: string | null;
  updatedAt: string | null;
}

export interface Message {
  seq: number;
  messageId: string;
  threadId: string;
  type: string;
  priority: string;
  from: string;
  to: string;
  createdAt: string | null;
  title: string;
  origin: string;
  requiresApproval: boolean;
  countsAsUser: boolean;
  session: string | null;
  readBy: string[];
  envelope: Fields | null;
}

export interface Decision {
  seq: number | null;
  messageId: string;
  type: string;
  target: string | null;
  taskId: string | null;
  state: string | null;
  reason: string | null;
  decidedBy: string | null;
  decidedAt: string | null;
  origin: string;
  countsAsUser: boolean;
}

export interface Overview {
  threads: Thread[];
  tasks: Task[];
  findings: Finding[];
  messages: Message[];
  decisions: Decision[];
  pending: Task[];
  total: number | null;
}

function session(v: unknown): SessionRef | null {
  const f = fields(v);
  const id = text(f.sessionId);
  return id ? { agent: text(f.agent) ?? '?', sessionId: id, projectRoot: text(f.projectRoot) } : null;
}

function thread(v: unknown): Thread | null {
  const f = fields(v);
  const id = text(f.threadId);
  if (!id) return null;
  return {
    threadId: id,
    title: text(f.title) ?? '',
    messages: num(f.messages) ?? 0,
    participants: strings(f.participants),
    lastSeq: num(f.lastSeq),
    updatedAt: text(f.updatedAt),
    lastType: text(f.lastType),
    sessions: list(f.sessions).map(session).filter((s): s is SessionRef => s !== null),
  };
}

export function parseTask(v: unknown): Task | null {
  const f = fields(v);
  const id = text(f.taskId);
  if (!id) return null;
  return {
    taskId: id,
    title: text(f.title) ?? '',
    state: text(f.state) ?? 'unknown',
    approval: text(f.approval) ?? 'not needed',
    approvalCounts: typeof f.approvalCounts === 'boolean' ? f.approvalCounts : null,
    approvalBy: text(f.approvalBy),
    approvalAt: text(f.approvalAt),
    approvalOrigin: text(f.approvalOrigin),
    requester: text(f.requester),
    assignee: text(f.assignee),
    autonomy: text(f.autonomy),
    requestId: text(f.requestId),
    threadId: text(f.threadId),
    updatedAt: text(f.updatedAt),
    durable: list(f.durable).map((d) => {
      const g = fields(d);
      return { agent: text(g.agent) ?? '?', sessionId: text(g.sessionId) ?? '', durableTask: text(g.durableTask) ?? '', state: text(g.state) ?? '' };
    }).filter((d) => d.sessionId !== '' && d.durableTask !== ''),
  };
}

function finding(v: unknown): Finding | null {
  const f = fields(v);
  const id = text(f.findingId);
  if (!id) return null;
  return {
    findingId: id,
    title: text(f.title) ?? '',
    severity: text(f.severity),
    state: text(f.state) ?? 'reported',
    version: text(f.version),
    pullRequest: text(f.pullRequest),
    reportedBy: text(f.reportedBy),
    updatedAt: text(f.updatedAt),
  };
}

export function parseMessage(v: unknown): Message | null {
  const f = fields(v);
  const id = text(f.messageId);
  const seq = num(f.seq);
  if (!id || seq === null) return null;
  const envelope = f.envelope && typeof f.envelope === 'object' && !Array.isArray(f.envelope) ? (f.envelope as Fields) : null;
  return {
    seq,
    messageId: id,
    threadId: text(f.threadId) ?? '',
    type: text(f.type) ?? '?',
    priority: text(f.priority) ?? 'P2',
    from: text(f.from) ?? '?',
    to: text(f.to) ?? '?',
    createdAt: text(f.createdAt),
    title: text(f.title) ?? '',
    origin: text(f.origin) ?? 'local',
    requiresApproval: f.requiresApproval === true,
    countsAsUser: f.countsAsUser === true,
    session: text(f.session),
    readBy: strings(f.readBy),
    envelope,
  };
}

function decision(v: unknown): Decision | null {
  const f = fields(v);
  const id = text(f.messageId);
  if (!id) return null;
  return {
    seq: num(f.seq),
    messageId: id,
    type: text(f.type) ?? '?',
    target: text(f.target),
    taskId: text(f.taskId),
    state: text(f.state),
    reason: text(f.reason),
    decidedBy: text(f.decidedBy),
    decidedAt: text(f.decidedAt),
    origin: text(f.origin) ?? 'local',
    countsAsUser: f.countsAsUser === true,
  };
}

const keep = <T,>(items: (T | null)[]): T[] => items.filter((x): x is T => x !== null);

/** The `overview` answer, or null when it is not one. */
export function parseOverview(v: unknown): Overview | null {
  const f = fields(v);
  if (!Array.isArray(f.tasks) && !Array.isArray(f.threads)) return null;
  return {
    threads: keep(list(f.threads).map(thread)),
    tasks: keep(list(f.tasks).map(parseTask)),
    findings: keep(list(f.findings).map(finding)),
    messages: keep(list(f.messages).map(parseMessage)),
    decisions: keep(list(f.decisions).map(decision)),
    pending: keep(list(f.pending).map(parseTask)),
    total: num(f.total),
  };
}

export interface ThreadDetail {
  threadId: string;
  messages: Message[];
  sessions: SessionRef[];
  decisions: Decision[];
}

export function parseThread(v: unknown): ThreadDetail | null {
  const f = fields(v);
  const id = text(f.threadId);
  if (!id) return null;
  return {
    threadId: id,
    messages: keep(list(f.messages).map(parseMessage)),
    sessions: keep(list(f.sessions).map(session)),
    decisions: keep(list(f.decisions).map(decision)),
  };
}

export type Tone = 'warn' | 'danger' | 'ok' | 'info' | 'muted' | undefined;

/** The approval chip of a task: what it says, its icon and tone. */
export function approvalBadge(task: Pick<Task, 'approval' | 'approvalCounts' | 'approvalOrigin'>): { label: string; icon: string; tone: Tone } {
  const a = task.approval;
  if (a === 'needed') return { label: 'waiting for approval', icon: 'warning', tone: 'warn' };
  if (a === 'not needed') return { label: 'no approval needed', icon: 'info', tone: 'muted' };
  const granted = a.startsWith('granted');
  if (task.approvalCounts === false || a.includes('(')) {
    // Shown, never counted: it was written on another machine.
    return { label: `${granted ? 'granted' : 'denied'} elsewhere (not local)`, icon: 'globe', tone: 'warn' };
  }
  return granted
    ? { label: 'approved', icon: 'pass', tone: 'ok' }
    : { label: 'denied', icon: 'error', tone: 'danger' };
}

/** A task that may still be approved or denied here. */
export function canDecide(task: Pick<Task, 'approval' | 'approvalCounts'>): boolean {
  return task.approval === 'needed' || (task.approvalCounts === false && !task.approval.startsWith('not'));
}

export function stateTone(state: string): Tone {
  switch (state) {
    case 'done': return 'ok';
    case 'failed': case 'declined': return 'danger';
    case 'cancelled': return 'muted';
    case 'in-progress': case 'accepted': case 'partial': return 'info';
    case 'requested': return 'warn';
    default: return undefined;
  }
}

export function findingTone(state: string): Tone {
  switch (state) {
    case 'fixed': case 'released': case 'verified': return 'ok';
    case 'wontfix': return 'muted';
    case 'triaged': return 'info';
    default: return 'warn';
  }
}

/** Who decided, when, and whether it counts: one line for a decision. */
export function decisionLine(d: Decision, when: (iso: string | null) => string): string {
  const what = d.type === 'approval.grant' ? 'Approved' : d.type === 'approval.deny' ? 'Denied' : `Moved to ${d.state ?? '?'}`;
  const who = d.decidedBy ? ` by ${d.decidedBy}` : '';
  const where = d.countsAsUser ? '' : ` · ${d.origin}, not local: shown, not counted`;
  return `${what}${who} · ${when(d.decidedAt)}${d.reason ? ` · ${d.reason}` : ''}${where}`;
}

/** The arguments of a decision call, or a reason it cannot be sent. */
export function decisionArgs(
  action: 'approve' | 'deny' | 'move',
  input: { message?: string | null; task?: string | null; state?: string | null; reason?: string; note?: string },
): { ok: true; args: Record<string, unknown> } | { ok: false; error: string } {
  const reason = (input.reason ?? '').trim();
  const note = (input.note ?? '').trim();
  if (action === 'move') {
    if (!input.task) return { ok: false, error: 'Choose a task.' };
    if (!input.state || !(MOVE_STATES as readonly string[]).includes(input.state)) return { ok: false, error: 'Choose a state.' };
    return { ok: true, args: { action, task: input.task, state: input.state, ...(reason ? { reason } : {}) } };
  }
  const message = input.message ?? input.task;
  if (!message) return { ok: false, error: 'This task has no request message.' };
  if (action === 'deny' && !reason) return { ok: false, error: 'A denial needs a reason.' };
  if (action === 'deny') return { ok: true, args: { action, message, reason } };
  return { ok: true, args: { action, message, ...(note ? { note } : {}) } };
}

/** Decisions about one task: by task id, or by the request they answer. */
export function decisionsOf(task: Pick<Task, 'taskId' | 'requestId'>, decisions: readonly Decision[]): Decision[] {
  return decisions.filter((d) => d.taskId === task.taskId || (task.requestId !== null && d.target === task.requestId));
}
