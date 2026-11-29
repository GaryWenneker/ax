// What the "Removed policy" card knows without React: how an
// `ax_policy_index action=history` answer reads, and which bundled rules and
// skills are removed from the project right now.

export interface RemovedItem {
  /** The id a restore takes: the path of the bundled file, such as `rules/x.mdc`. */
  id: string;
  kind: 'rule' | 'skill';
  /** The name a person knows it by. */
  name: string;
  /** When it was removed, in milliseconds. 0 when unknown. */
  at: number;
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string => (typeof v === 'string' ? v : '');

/** `rules/english-only.mdc` is "english-only"; `skills/startup/SKILL.md` is "startup". */
export function itemName(id: string): string {
  const rule = /^rules\/(.+)\.mdc$/.exec(id);
  if (rule?.[1]) return rule[1];
  const skill = /^skills\/(.+?)(\/SKILL\.md)?$/.exec(id);
  if (skill?.[1]) return skill[1];
  return id;
}

/**
 * The items whose latest event is `removed`, newest removal first. Events
 * arrive oldest first. `null` when the answer is not a history.
 */
export function removedItems(raw: unknown): RemovedItem[] | null {
  if (!isRecord(raw) || !Array.isArray(raw.entries)) return null;
  const latest = new Map<string, { id: string; kind: 'rule' | 'skill'; action: string; at: number }>();
  for (const entry of raw.entries) {
    if (!isRecord(entry)) continue;
    const id = text(entry.item_id);
    const kind = text(entry.kind);
    // Only what belongs to the project: a rule or a skill.
    if (!id || (kind !== 'rule' && kind !== 'skill')) continue;
    const at = typeof entry.at === 'number' && Number.isFinite(entry.at) ? entry.at : 0;
    latest.set(`${kind}:${id}`, { id, kind, action: text(entry.action), at });
  }
  return [...latest.values()]
    .filter((item) => item.action === 'removed')
    .map(({ id, kind, at }) => ({ id, kind, name: itemName(id), at }))
    .sort((a, b) => b.at - a.at || a.name.localeCompare(b.name));
}

export function removedSummary(items: readonly RemovedItem[]): string {
  if (items.length === 0) return 'No bundled rule or skill is removed from this project.';
  const rules = items.filter((item) => item.kind === 'rule').length;
  const skills = items.length - rules;
  const part = (count: number, word: string) => `${count} ${word}${count === 1 ? '' : 's'}`;
  return `${[rules ? part(rules, 'rule') : '', skills ? part(skills, 'skill') : ''].filter(Boolean).join(' and ')} that came with Ax ${items.length === 1 ? 'is' : 'are'} removed from this project.`;
}
