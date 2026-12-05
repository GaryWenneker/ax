// One action on many rows. The server has single-item calls only, so a bulk
// action sends them one after the other and reports how each went.

export interface BulkOutcome<T> {
  done: T[];
  failed: { item: T; error: string }[];
}

/** The rows a switch still has to change; rows already in that state are skipped. */
export function needing<T extends { enabled: boolean }>(items: readonly T[], enabled: boolean): T[] {
  return items.filter((item) => item.enabled !== enabled);
}

/**
 * Runs `action` for each item, one at a time and in order. A failure is
 * recorded and the run goes on. `onProgress` gets (finished, total) after
 * every item.
 */
export async function runBulk<T>(
  items: readonly T[],
  action: (item: T) => Promise<unknown>,
  onProgress?: (finished: number, total: number) => void,
): Promise<BulkOutcome<T>> {
  const outcome: BulkOutcome<T> = { done: [], failed: [] };
  for (const [index, item] of items.entries()) {
    try {
      await action(item);
      outcome.done.push(item);
    } catch (e) {
      outcome.failed.push({ item, error: e instanceof Error && e.message ? e.message : 'The change was refused' });
    }
    onProgress?.(index + 1, items.length);
  }
  return outcome;
}

/** "1 rule", "9 rules", "2 memories". */
export function countOf(n: number, one: string, many = `${one}s`): string {
  return `${n} ${n === 1 ? one : many}`;
}

/** The one toast after a run: `all(n)` when everything went through, else the counts and the first reason. */
export function bulkMessage(
  ok: number,
  failed: readonly { label: string; error: string }[],
  text: { all: (n: number) => string; verb: string },
): { tone: 'ok' | 'err'; text: string } {
  const first = failed[0];
  if (!first) return { tone: 'ok', text: text.all(ok) };
  return { tone: 'err', text: `${ok} of ${ok + failed.length} ${text.verb}. ${failed.length} failed: ${first.label} (${first.error})` };
}

/** The names in a confirm dialog: the first `max`, then "and N more". */
export function confirmList(labels: readonly string[], max = 10): string {
  const shown = labels.slice(0, max).join(', ');
  return labels.length > max ? `${shown} and ${labels.length - max} more` : shown;
}
