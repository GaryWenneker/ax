import type { FilterEdge } from './graphFilter.ts';

export interface Incidence {
  node: number;
  edge: number;
}

export type NeighborIndex = Incidence[][];

export interface Highlight {
  nodes: Set<number>;
  edges: Set<number>;
}

/** How long the selection takes to lock on to its node. */
export const SELECTION_LOCK_MS = 420;
/** One full lap of the orbiting dots around the selected node. */
export const SELECTION_ORBIT_MS = 4200;
/** One breath of the selection glow. */
export const SELECTION_BREATH_MS = 2600;

/**
 * The selection look `elapsedMs` after the selection. It keeps going for as
 * long as the node is selected:
 * - `lock` 1 → 0: the outer outline closes in on the node (ease-out), once;
 * - `orbit` 0 → 1: where the dots on the outer outline are on their lap,
 *   counter-clockwise, looping;
 * - `glow` 0 → 1: a slow breath of the inner outline's glow, looping.
 * Under reduced motion everything holds still: no lock-on, no orbit, a steady glow.
 */
export function selectionLook(elapsedMs: number, reduceMotion = false): { lock: number; orbit: number; glow: number } {
  if (reduceMotion) return { lock: 0, orbit: 0, glow: 0.6 };
  const t = Math.max(0, elapsedMs);
  const l = Math.min(1, t / SELECTION_LOCK_MS);
  const lock = (1 - l) * (1 - l) * (1 - l);
  const orbit = (t % SELECTION_ORBIT_MS) / SELECTION_ORBIT_MS;
  const glow = 0.5 - 0.5 * Math.cos((2 * Math.PI * (t % SELECTION_BREATH_MS)) / SELECTION_BREATH_MS);
  return { lock, orbit, glow };
}

export function buildNeighbors(nodeCount: number, edges: FilterEdge[]): NeighborIndex {
  const index: NeighborIndex = Array.from({ length: nodeCount }, () => []);
  edges.forEach((e, i) => {
    index[e.source]?.push({ node: e.target, edge: i });
    index[e.target]?.push({ node: e.source, edge: i });
  });
  return index;
}

export function highlightFor(hovered: number | null, index: NeighborIndex): Highlight {
  const nodes = new Set<number>();
  const edges = new Set<number>();
  if (hovered == null) return { nodes, edges };
  nodes.add(hovered);
  for (const inc of index[hovered] ?? []) {
    nodes.add(inc.node);
    edges.add(inc.edge);
  }
  return { nodes, edges };
}
