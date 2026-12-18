// Per rule and skill use in preflight: what `ax_logs` with `quality.items`
// returns, read into typed figures for the Rules and Skills pages.

/** How one rule or skill fared over the period. */
export interface ItemUse {
  id: string;
  kind: string;
  deliveredBody: number;
  deliveredPointer: number;
  /** Deliveries in turns with evidence of what the agent did. */
  scored: number;
  used: number;
  opened: number;
  missed: number;
  chars: number;
  useRate: number | null;
  lastSeen: number;
  agents: Record<string, number>;
  how: Record<string, number>;
}

export interface PolicyUse {
  calls: number;
  observedCalls: number;
  since: number;
  byId: ReadonlyMap<string, ItemUse>;
}

const num = (v: unknown): number => (typeof v === 'number' && Number.isFinite(v) ? v : 0);
const counts = (v: unknown): Record<string, number> => {
  const out: Record<string, number> = {};
  if (v && typeof v === 'object') {
    for (const [k, n] of Object.entries(v as Record<string, unknown>)) {
      if (typeof n === 'number') out[k] = n;
    }
  }
  return out;
};

/** The figures of an `ax_logs` `quality.items` answer, or null for anything else. */
export function policyUseFrom(raw: unknown): PolicyUse | null {
  if (!raw || typeof raw !== 'object') return null;
  const r = raw as Record<string, unknown>;
  if (!Array.isArray(r.items) || typeof r.calls !== 'number') return null;
  const byId = new Map<string, ItemUse>();
  for (const it of r.items) {
    if (!it || typeof it !== 'object') continue;
    const i = it as Record<string, unknown>;
    if (typeof i.id !== 'string' || !i.id) continue;
    byId.set(i.id.toLowerCase(), {
      id: i.id,
      kind: typeof i.kind === 'string' ? i.kind : 'rule',
      deliveredBody: num(i.deliveredBody),
      deliveredPointer: num(i.deliveredPointer),
      scored: num(i.scored),
      used: num(i.used),
      opened: num(i.opened),
      missed: num(i.missed),
      chars: num(i.chars),
      useRate: typeof i.useRate === 'number' ? i.useRate : null,
      lastSeen: num(i.lastSeen),
      agents: counts(i.agents),
      how: counts(i.how),
    });
  }
  return { calls: r.calls, observedCalls: num(r.observedCalls), since: num(r.since), byId };
}

/** One line for a rule or skill: how often it was sent and used. */
export function useSummary(use: ItemUse | undefined, calls: number): string {
  if (!use) return calls > 0 ? `Not sent in ${calls} preflight calls.` : 'No preflight calls in this period.';
  const sent = use.deliveredBody + use.deliveredPointer;
  const parts = [`Sent in ${sent} of ${calls} preflight calls`];
  if (use.deliveredPointer > 0) parts[0] += ` (${use.deliveredPointer} by name only)`;
  parts.push(
    use.scored > 0
      ? `used in ${use.used} of ${use.scored} turns with evidence (${Math.round((use.useRate ?? 0) * 100)}%)`
      : 'no turn with evidence of what the agent did',
  );
  if (use.missed > 0) parts.push(`fetched ${use.missed}× when preflight had not sent it`);
  return `${parts.join('; ')}.`;
}

/** The agents that got it, most first: "copilot-cli 12, claude 3". */
export function agentLine(use: ItemUse): string {
  return Object.entries(use.agents)
    .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
    .map(([a, n]) => `${a} ${n}`)
    .join(', ');
}

/** How the turns used it, most first: "reported used 3, named in the turn 2". */
export function howLine(use: ItemUse): string {
  return Object.entries(use.how)
    .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
    .map(([h, n]) => `${h} ${n}`)
    .join(', ');
}
