// What the Governance page knows without React (P13 decisions 6 and 9): the
// read-only `governance` action of `ax_admin`. The answer (P13-R04) has a
// `state`: `enabled` (the project's state file was read), `disabled` (no
// `governance.stateFile`, ADR-010) or `invalid` (a setting or file that
// cannot be used, with the reason). The page is shown unless it is `disabled`.
// Pink Gate is always shown PAUSED (spec §1.6), from this file and not from the
// answer: a server or file that says otherwise only adds a warning, and the
// page has no control for it.

/** The arguments of the governance answer. */
export const GOVERNANCE_ARGS: Readonly<Record<string, unknown>> = { action: 'governance' };

export type GovernanceState = 'enabled' | 'disabled' | 'invalid';

const STATES: readonly GovernanceState[] = ['enabled', 'disabled', 'invalid'];

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string | null => (typeof v === 'string' && v.trim() ? v : null);
const texts = (v: unknown): string[] => (Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string' && x.trim() !== '') : []);

/** The state of an answer, or null when it is not a governance answer. */
function stateOf(raw: unknown): GovernanceState | null {
  if (!isRecord(raw)) return null;
  const given = raw.state;
  return STATES.find((state) => state === given) ?? null;
}

/**
 * Whether the Governance page is shown, from the answer of `ax_admin`
 * `governance`: false when the answer says it is `disabled`, `null` when it is
 * not an answer at all (an older server, or an error), so the page stays hidden.
 * An `invalid` answer is shown, so the owner sees why the file cannot be read.
 */
export function governanceShown(raw: unknown): boolean | null {
  const state = stateOf(raw);
  if (state === null) return null;
  return state !== 'disabled';
}

/** Pink Gate as the page shows it. A constant: nothing in an answer changes it. */
export interface PinkGateView {
  status: 'PAUSED';
  /** What PAUSED means, as label and value pairs, for a read-only list. */
  facts: readonly (readonly [string, string])[];
}

/** Pink Gate as ax reports it (P13 decision 6): PAUSED, no threshold, no scoring, nothing automatic. */
export const PINK_GATE: PinkGateView = {
  status: 'PAUSED',
  facts: [
    ['Threshold', 'none'],
    ['Scoring', 'off'],
    ['Automatic activation', 'off'],
    ['Automatic corrective rounds', 'off'],
  ],
};

/** The fields of the constant the answer is compared with, and the value each must have. */
const PINK_GATE_FIELDS: readonly (readonly [string, unknown])[] = [
  ['status', 'PAUSED'],
  ['threshold', null],
  ['scoringEnabled', false],
  ['automaticActivation', false],
  ['automaticCorrectiveRounds', false],
];

export interface GovernanceStep {
  id: string;
  status: string | null;
}

export interface GovernancePhase {
  id: string;
  title: string | null;
  status: string | null;
  steps: GovernanceStep[];
  ownerDecisions: string[];
}

export interface GovernanceView {
  state: GovernanceState;
  /** Why the view is disabled or invalid; null when enabled. */
  reason: string | null;
  /** The configured state file, relative to the project, when there is one. */
  stateFile: string | null;
  phases: GovernancePhase[];
  /** Every owner-decision id of the file. */
  ownerDecisions: string[];
  /** Always PAUSED. */
  pinkGate: PinkGateView;
  /** The server's warnings (a file whose Pink Gate is not PAUSED) and any answer that disagrees with PAUSED. */
  warnings: string[];
}

function phaseOf(raw: unknown): GovernancePhase | null {
  if (!isRecord(raw)) return null;
  const id = text(raw.id);
  if (!id) return null;
  const steps = Array.isArray(raw.steps)
    ? raw.steps.flatMap((step): GovernanceStep[] => {
      if (!isRecord(step)) return [];
      const stepId = text(step.id);
      return stepId ? [{ id: stepId, status: text(step.status) }] : [];
    })
    : [];
  return { id, title: text(raw.title), status: text(raw.status), steps, ownerDecisions: texts(raw.ownerDecisions) };
}

/**
 * A warning for every Pink Gate field of the answer that is not the constant.
 * The value is only named; it is never used.
 */
export function pinkGateWarnings(raw: unknown): string[] {
  if (!isRecord(raw)) return [];
  const gate = raw.pinkGate;
  if (gate === undefined) return [];
  if (!isRecord(gate)) return ['The answer holds no readable Pink Gate; it is shown PAUSED.'];
  return PINK_GATE_FIELDS.flatMap(([field, expected]) => {
    const value = gate[field];
    if (value === expected) return [];
    return [`The answer says Pink Gate ${field} is ${JSON.stringify(value ?? null)}; ax keeps it ${JSON.stringify(expected)}, so it is shown PAUSED.`];
  });
}

/** The view of an answer of `ax_admin` `governance`, or null when it is not one. */
export function governanceFrom(raw: unknown): GovernanceView | null {
  const state = stateOf(raw);
  if (state === null || !isRecord(raw)) return null;
  const phases = Array.isArray(raw.phases) ? raw.phases.map(phaseOf).filter((p): p is GovernancePhase => p !== null) : [];
  return {
    state,
    reason: text(raw.reason),
    stateFile: text(raw.stateFile),
    phases,
    ownerDecisions: texts(raw.ownerDecisions),
    pinkGate: PINK_GATE,
    warnings: [...texts(raw.warnings), ...pinkGateWarnings(raw)],
  };
}

