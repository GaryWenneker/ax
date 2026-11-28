/**
 * Editor state shared by the rule and skill workspaces: a frontmatter object,
 * the markdown body and the chip lists (globs, triggers, tags) edited on their own.
 */

/** Serialized editor contents; two equal snapshots mean no unsaved edits. */
export function policyDocSnapshot(fm: unknown, body: string, lists: string[][]): string {
  return JSON.stringify([fm, body, ...lists]);
}

/** True once the editor differs from the snapshot taken at load or save. */
export function policyDocDirty(saved: string | null, current: string | null): boolean {
  return saved !== null && current !== null && current !== saved;
}

export interface LoadedPolicyDoc<Fm> {
  fm: Fm;
  body: string;
  lists: string[][];
  snapshot: string;
}

/** Editor state for a doc fresh from the server. */
export function loadedPolicyDoc<Raw, Fm>(
  doc: { frontmatter: Raw; body: string },
  normalize: (fm: Raw) => Fm,
  listsOf: (fm: Fm) => string[][],
): LoadedPolicyDoc<Fm> {
  const fm = normalize(doc.frontmatter);
  const lists = listsOf(fm);
  return { fm, body: doc.body, lists, snapshot: policyDocSnapshot(fm, doc.body, lists) };
}
