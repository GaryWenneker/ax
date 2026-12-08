// What the Governance page knows without React (P13 decisions 6 and 9): the
// read-only `governance` action of `ax_admin`. The page is shown only when the
// answer is not `disabled` (a project without `governance.stateFile`, ADR-010).
// Pink Gate is shown PAUSED, with no control. P13-R05 fixes the action and the
// visibility reader the shell uses; P13-R08 reads the rest of the answer and
// aligns `governanceShown` with the answer shape of P13-R04.

/** The arguments of the governance answer. */
export const GOVERNANCE_ARGS: Readonly<Record<string, unknown>> = { action: 'governance' };

/**
 * Whether the Governance page is shown, from the answer of `ax_admin`
 * `governance`: false when the answer says it is `disabled`, `null` when it is
 * not an answer at all (an older server, or an error), so the page stays hidden.
 */
export function governanceShown(raw: unknown): boolean | null {
  if (typeof raw !== 'object' || raw === null || Array.isArray(raw)) return null;
  const answer = raw as { state?: unknown; status?: unknown };
  return answer.state !== 'disabled' && answer.status !== 'disabled';
}
