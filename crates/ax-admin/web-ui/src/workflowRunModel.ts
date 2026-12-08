// The live run view of a workflow (agent-orchestration-overhaul SPEC-10 U5,
// scenario 5): each node's state in words and a tone, why it is blocked or
// failed, what it produced, and which actions its state allows. No React.
import type { WorkflowDoc } from './workflowDesign';

export type Tone = 'ok' | 'warn' | 'danger' | 'info' | 'dim';
export type NodeAction = 'approve' | 'reject' | 'retry';

/** The states a person sees (U5), each with its words and tone. */
export const LIVE_STATES: Readonly<Record<string, { label: string; tone: Tone }>> = {
  pending: { label: 'Pending', tone: 'dim' },
  queued: { label: 'Queued', tone: 'info' },
  running: { label: 'Running', tone: 'info' },
  'approval-required': { label: 'Approval required', tone: 'warn' },
  blocked: { label: 'Blocked', tone: 'warn' },
  completed: { label: 'Completed', tone: 'ok' },
  failed: { label: 'Failed', tone: 'danger' },
  skipped: { label: 'Skipped', tone: 'dim' },
  cancelled: { label: 'Cancelled', tone: 'warn' },
};

export interface LiveNode {
  node: string;
  /** The stored state the engine moves. */
  state: string;
  /** The state a person sees, as the server reads it. */
  liveState: string;
  message: string;
  runId: string | null;
  output?: unknown;
  attempt: number;
  retriesUsed: number;
}

export interface LiveRun {
  id: string;
  workflowId: string;
  version: number | null;
  /** `running`, `completed`, `failed` or `cancelled`. */
  state: string;
  createdAt: number | null;
  endedAt: number | null;
  nodes: LiveNode[];
  /** The definition the run was started with; null from a server that does not send it. */
  definition: WorkflowDoc | null;
}

const isRecord = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null && !Array.isArray(value);
const text = (value: unknown): string => (typeof value === 'string' ? value : '');
const num = (value: unknown): number | null => (typeof value === 'number' && Number.isFinite(value) ? value : null);

/** A `workflowRun` answer as a run, or null when it is not one. */
export function parseLiveRun(raw: unknown): LiveRun | null {
  if (!isRecord(raw) || !text(raw.id)) return null;
  const nodes = Array.isArray(raw.nodes) ? raw.nodes.filter(isRecord) : [];
  return {
    id: text(raw.id),
    workflowId: text(raw.workflowId),
    version: num(raw.workflowVersion),
    state: text(raw.state),
    createdAt: num(raw.createdAt),
    endedAt: num(raw.endedAt),
    nodes: nodes.map((n) => ({
      node: text(n.node), state: text(n.state), liveState: text(n.liveState), message: text(n.message),
      runId: text(n.runId) || null, output: n.output, attempt: num(n.attempt) ?? 1, retriesUsed: num(n.retriesUsed) ?? 0,
    })),
    definition: isRecord(raw.workflow) ? raw.workflow : null,
  };
}

/** The live state of a node; read from the stored state when the server sends none. */
export function liveStateOf(node: Pick<LiveNode, 'state' | 'liveState'>): string {
  if (node.liveState) return node.liveState;
  return node.state === 'waiting_for_approval' ? 'approval-required' : node.state;
}

/** The words of a state; one this admin does not know is shown as it is. */
export function stateLabel(state: string): string {
  return LIVE_STATES[state]?.label ?? state.replace(/[_-]/g, ' ');
}

export function stateTone(state: string): Tone {
  return LIVE_STATES[state]?.tone ?? 'dim';
}

/** A run goes on, and is read again, while it is `running`. */
export function isLive(run: Pick<LiveRun, 'state'>): boolean {
  return run.state === 'running';
}

export function canCancel(run: Pick<LiveRun, 'state'>): boolean {
  return run.state === 'running';
}

/**
 * What a person can do with a node: Approve and Reject while it waits for a
 * person (an approval node, or an agent node whose run waits for run
 * approval) in a run that goes on; Retry when it failed, is blocked or was
 * cancelled (the server reopens an ended run).
 */
export function nodeActions(run: Pick<LiveRun, 'state'>, node: Pick<LiveNode, 'state' | 'liveState'>): NodeAction[] {
  if (liveStateOf(node) === 'approval-required' && isLive(run)) return ['approve', 'reject'];
  if (['failed', 'blocked', 'cancelled'].includes(node.state)) return ['retry'];
  return [];
}

/** A question the run view asks before it acts: cancel the run, or approve or reject a node. */
export type RunQuestion = { kind: 'cancel' } | { kind: 'approve' | 'reject'; node: string };

/**
 * Why a question that is open no longer fits the run as it was read again
 * (review 10-R4 A4): the node was approved or rejected elsewhere, or the run
 * ended. Null while the action is still offered.
 */
export function questionGone(run: Pick<LiveRun, 'state' | 'nodes'>, asking: RunQuestion | null): string | null {
  if (!asking) return null;
  if (asking.kind === 'cancel') return canCancel(run) ? null : `The run is no longer running: it is ${stateLabel(run.state).toLowerCase()}.`;
  const node = run.nodes.find((n) => n.node === asking.node);
  if (!node) return `${asking.node} is no longer in this run.`;
  if (nodeActions(run, node).includes(asking.kind)) return null;
  const now = isLive(run) ? `it is ${stateLabel(liveStateOf(node)).toLowerCase()} now` : `the run is ${stateLabel(run.state).toLowerCase()}`;
  return `${asking.node} is no longer waiting for approval: ${now}.`;
}

/** The most characters `workflowReject` takes as its reason (the server's MAX_REJECT_REASON). */
export const REJECT_REASON_MAX = 2000;

/**
 * The question still open after its action answered (review round 5, A2): a
 * refused Reject stays open, so the typed reason is kept and the refusal is
 * said in the dialog. Any other question, and every accepted action, closes.
 */
export function questionAfter(asking: RunQuestion | null, ok: boolean): RunQuestion | null {
  return !ok && asking?.kind === 'reject' ? asking : null;
}

/**
 * Rust's `str::trim` set: the Unicode White_Space property (review 10-R7,
 * finding 1). It differs from JS `trim()`, which also strips U+FEFF and
 * keeps U+0085.
 */
const WS = '\\t-\\r \\u0085\\u00A0\\u1680\\u2000-\\u200A\\u2028\\u2029\\u202F\\u205F\\u3000';
const RUST_TRIM = new RegExp(`^[${WS}]+|[${WS}]+$`, 'g');

/** Trims `text` exactly as Rust's `str::trim` does. */
export function rustTrim(text: string): string {
  return text.replace(RUST_TRIM, '');
}

/**
 * The length of a reason as the server counts it (review 10-R6, finding 1;
 * 10-R7, finding 1): trimmed like Rust `str::trim`, in Unicode characters
 * (code points), not UTF-16 units, so one emoji is one character.
 */
export function reasonLength(text: string): number {
  return [...rustTrim(text)].length;
}

/** How much of the reason's limit is used, said under the field. */
export function reasonCount(text: string, max: number = REJECT_REASON_MAX): string {
  const used = reasonLength(text);
  return `${used} of ${max} characters${used === max ? ': the limit' : ''}.`;
}

/**
 * How far the reason is over its limit, said in the dialog while its action
 * is held; empty while it fits. The field never cuts what is typed or pasted.
 */
export function reasonOver(text: string, max: number = REJECT_REASON_MAX): string {
  const over = reasonLength(text) - max;
  if (over <= 0) return '';
  return `${over} character${over === 1 ? '' : 's'} over the limit.`;
}

/**
 * What the dialog's live region says when the text crosses its limit (review
 * 10-R7, finding 2): only the crossings, built from the held action's label,
 * so typing on either side of the limit says nothing new. Null: no crossing.
 */
export function limitNotice(wasOver: boolean, isOver: boolean, label: string): string | null {
  if (wasOver === isOver) return null;
  return isOver ? `Too long: ${label} is held.` : `Within the limit: ${label} is available again.`;
}

/** How long the back-within-the-limit notice stays in the live region before it clears. */
export const LIMIT_NOTICE_CLEAR_MS = 5000;

/** Why a node is where it is: the reason it is blocked, the error it failed with, or its message. */
export function nodeNote(node: Pick<LiveNode, 'state' | 'liveState' | 'message'>): string | null {
  const message = node.message.trim();
  const live = liveStateOf(node);
  if (live === 'blocked') return `Reason: ${message.replace(/^blocked:\s*/, '') || 'none was recorded'}`;
  if (live === 'failed') return `Error: ${message || 'no reason was recorded'}`;
  return message || null;
}

const SUMMARY_MAX = 80;

/** A node's structured output in one short line, or null when it has none. */
export function outputSummary(output: unknown): string | null {
  if (output === undefined || output === null) return null;
  const line = isRecord(output)
    ? Object.entries(output).map(([key, value]) => `${key}: ${JSON.stringify(value)}`).join(', ')
    : JSON.stringify(output);
  if (!line) return null;
  return line.length > SUMMARY_MAX ? `${line.slice(0, SUMMARY_MAX - 1)}…` : line;
}
