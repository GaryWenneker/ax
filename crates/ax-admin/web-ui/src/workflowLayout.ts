// The workflow designer's layout (agent-orchestration-overhaul SPEC-10 U1):
// a pure, deterministic layered layout. Longest-path layers, barycenter
// ordering to reduce crossings (long edges pass through placeholder slots),
// node sizes from the label width, and orthogonal edge routes. Stored
// positions (the workflow's `layout`, Q10-9) win over the computed ones.

export interface LayoutNodeIn {
  id: string;
  /** The first line: the node id. */
  label: string;
  /** The second line: the kind and what it runs. */
  sub?: string;
}
export interface LayoutEdge {
  from: string;
  to: string;
  /** A guard label drawn on the edge; the gap it crosses is made wide enough for it. */
  label?: string | null;
}
export interface Point { x: number; y: number }
export interface Box { x: number; y: number; w: number; h: number }

export const NODE_H = 56;
const MIN_W = 120;
const MAX_W = 280;
const LABEL_CHAR = 7.4;
const SUB_CHAR = 6.2;
const PAD = 28;
const GAP_X = 90;
const GAP_Y = 28;
const SLOT_H = 14;
const SWEEPS = 12;
/** Placeholder slots of long edges start with this; node ids cannot. */
const DUMMY = '~';

const EDGE_CHAR = 6.4;

/** The width of an edge label on the canvas, its frame included. */
export function labelWidth(label: string): number {
  return Math.round(label.length * EDGE_CHAR + 12);
}

/** The size of a node box: wide enough for its two lines of text, within bounds. */
export function nodeSize(label: string, sub = ''): { w: number; h: number } {
  const text = Math.max(label.length * LABEL_CHAR, sub.length * SUB_CHAR) + PAD;
  return { w: Math.round(Math.min(MAX_W, Math.max(MIN_W, text))), h: NODE_H };
}

/**
 * Longest-path layering: a node sits one layer after the last node it needs.
 * Edges to or from unknown ids are ignored. `null` when the edges make a cycle.
 */
export function longestPathLayers(ids: readonly string[], edges: readonly LayoutEdge[]): Map<string, number> | null {
  const known = new Set(ids);
  const preds = new Map<string, string[]>(ids.map((id) => [id, []]));
  for (const e of edges) if (known.has(e.from) && known.has(e.to)) preds.get(e.to)!.push(e.from);
  const layer = new Map<string, number>();
  let left = [...ids];
  while (left.length > 0) {
    const ready = left.filter((id) => preds.get(id)!.every((p) => layer.has(p)));
    if (ready.length === 0) return null;
    for (const id of ready) layer.set(id, Math.max(-1, ...preds.get(id)!.map((p) => layer.get(p)!)) + 1);
    left = left.filter((id) => !layer.has(id));
  }
  return layer;
}

/** Edge crossings between adjacent layers of `layers`; edges not between adjacent layers are not counted. */
export function crossings(layers: readonly (readonly string[])[], edges: readonly LayoutEdge[]): number {
  const where = new Map<string, { layer: number; pos: number }>();
  layers.forEach((ids, layer) => ids.forEach((id, pos) => where.set(id, { layer, pos })));
  const between = new Map<number, [number, number][]>();
  for (const e of edges) {
    const a = where.get(e.from);
    const b = where.get(e.to);
    if (!a || !b || b.layer !== a.layer + 1) continue;
    const list = between.get(a.layer) ?? [];
    list.push([a.pos, b.pos]);
    between.set(a.layer, list);
  }
  let count = 0;
  for (const list of between.values()) {
    for (let i = 0; i < list.length; i += 1) {
      for (let j = i + 1; j < list.length; j += 1) {
        const [u1, v1] = list[i]!;
        const [u2, v2] = list[j]!;
        if ((u1 - u2) * (v1 - v2) < 0) count += 1;
      }
    }
  }
  return count;
}

/** Long edges split into one-layer steps through placeholder slots. */
function expand(layer: Map<string, number>, edges: readonly LayoutEdge[]): { slots: Map<string, number>; steps: LayoutEdge[] } {
  const slots = new Map(layer);
  const steps: LayoutEdge[] = [];
  const seen = new Set<string>();
  for (const e of edges) {
    const a = layer.get(e.from);
    const b = layer.get(e.to);
    const key = `${e.from}\u0000${e.to}`;
    if (a === undefined || b === undefined || b <= a || seen.has(key)) continue;
    seen.add(key);
    let prev = e.from;
    for (let l = a + 1; l < b; l += 1) {
      const dummy = `${DUMMY}${e.from}>${e.to}@${l}`;
      slots.set(dummy, l);
      steps.push({ from: prev, to: dummy });
      prev = dummy;
    }
    steps.push({ from: prev, to: e.to });
  }
  return { slots, steps };
}

/**
 * The nodes per layer, in order. Without `reduce` the order is the insertion
 * order; with it, barycenter sweeps down and up keep the order with the fewest
 * crossings seen. Placeholder slots of long edges start with `~`.
 * A cycle puts every node in one layer.
 */
export function layeredOrder(nodes: readonly LayoutNodeIn[], edges: readonly LayoutEdge[], { reduce }: { reduce: boolean }): { layers: string[][]; crossings: number } {
  const ids = nodes.map((n) => n.id);
  const layer = longestPathLayers(ids, edges) ?? new Map(ids.map((id) => [id, 0]));
  const { slots, steps } = expand(layer, edges);
  const depth = Math.max(0, ...slots.values()) + (slots.size > 0 ? 1 : 0);
  let layers: string[][] = Array.from({ length: depth }, () => []);
  for (const [id, l] of slots) layers[l]!.push(id);
  let best = layers.map((ids) => [...ids]);
  let bestCount = crossings(best, steps);
  if (!reduce || bestCount === 0) return { layers: best, crossings: bestCount };
  const preds = new Map<string, string[]>();
  const succs = new Map<string, string[]>();
  for (const s of steps) {
    preds.set(s.to, [...(preds.get(s.to) ?? []), s.from]);
    succs.set(s.from, [...(succs.get(s.from) ?? []), s.to]);
  }
  const reorder = (target: number, fixed: number, neighbours: Map<string, string[]>) => {
    const pos = new Map(layers[fixed]!.map((id, i) => [id, i]));
    const keyed = layers[target]!.map((id, i) => {
      const near = (neighbours.get(id) ?? []).map((n) => pos.get(n)).filter((p): p is number => p !== undefined);
      // A node with no neighbour there keeps its place.
      const key = near.length > 0 ? near.reduce((a, b) => a + b, 0) / near.length : i;
      return { id, key, i };
    });
    keyed.sort((a, b) => a.key - b.key || a.i - b.i);
    layers[target] = keyed.map((k) => k.id);
  };
  for (let sweep = 0; sweep < SWEEPS; sweep += 1) {
    if (sweep % 2 === 0) for (let l = 1; l < layers.length; l += 1) reorder(l, l - 1, preds);
    else for (let l = layers.length - 2; l >= 0; l -= 1) reorder(l, l + 1, succs);
    const count = crossings(layers, steps);
    if (count < bestCount) {
      bestCount = count;
      best = layers.map((ids) => [...ids]);
      if (count === 0) break;
    }
    layers = layers.map((ids) => [...ids]);
  }
  return { layers: best, crossings: bestCount };
}

/** The automatic layout: a box per node, left to right by layer, each layer centred. */
export function autoLayout(nodes: readonly LayoutNodeIn[], edges: readonly LayoutEdge[]): { boxes: Map<string, Box>; width: number; height: number; crossings: number } {
  const { layers, crossings: count } = layeredOrder(nodes, edges, { reduce: true });
  const size = new Map(nodes.map((n) => [n.id, nodeSize(n.label, n.sub)]));
  const slotH = (id: string) => (id.startsWith(DUMMY) ? SLOT_H : NODE_H);
  const colW = layers.map((ids) => Math.max(0, ...ids.filter((id) => !id.startsWith(DUMMY)).map((id) => size.get(id)?.w ?? MIN_W)));
  const colH = layers.map((ids) => ids.reduce((sum, id) => sum + slotH(id), 0) + Math.max(0, ids.length - 1) * GAP_Y);
  const height = Math.max(0, ...colH);
  // The gap after a layer is wide enough for the labels of the edges that leave it.
  const layerOf = new Map<string, number>();
  layers.forEach((ids, l) => ids.forEach((id) => layerOf.set(id, l)));
  const gaps = layers.map((_, l) => Math.max(GAP_X, ...edges.filter((e) => e.label && layerOf.get(e.from) === l).map((e) => labelWidth(e.label!) + 24)));
  const boxes = new Map<string, Box>();
  let x = 0;
  layers.forEach((ids, l) => {
    let y = (height - colH[l]!) / 2;
    for (const id of ids) {
      const s = size.get(id);
      if (s) boxes.set(id, { x: Math.round(x + (colW[l]! - s.w) / 2), y: Math.round(y), w: s.w, h: s.h });
      y += slotH(id) + GAP_Y;
    }
    x += colW[l]! + gaps[l]!;
  });
  // The boxes in the order of the nodes, so equal input gives equal output.
  const ordered = new Map<string, Box>();
  for (const n of nodes) {
    const b = boxes.get(n.id);
    if (b) ordered.set(n.id, b);
  }
  return { boxes: ordered, width: Math.max(0, x - (gaps[gaps.length - 1] ?? 0)), height, crossings: count };
}

/** Every node's box: its stored position when it has one, else its automatic place. */
export function placeNodes(nodes: readonly LayoutNodeIn[], edges: readonly LayoutEdge[], stored: Readonly<Record<string, Point>>): Map<string, Box> {
  const auto = autoLayout(nodes, edges).boxes;
  const out = new Map<string, Box>();
  for (const n of nodes) {
    const s = stored[n.id];
    const a = auto.get(n.id)!;
    out.set(n.id, s && Number.isFinite(s.x) && Number.isFinite(s.y) ? { ...a, x: s.x, y: s.y } : a);
  }
  return out;
}

/**
 * An orthogonal route from the right side of `from` to the left side of `to`.
 * When `to` does not lie to the right, the route goes around below both boxes.
 */
export function routeEdge(from: Box, to: Box, obstacles: readonly Box[] = []): Point[] {
  const start = { x: from.x + from.w, y: from.y + from.h / 2 };
  const end = { x: to.x, y: to.y + to.h / 2 };
  const others = obstacles.filter((b) => b !== from && b !== to && !same(b, from) && !same(b, to));
  if (end.x >= start.x + 24) {
    const mid = Math.round((start.x + end.x) / 2);
    const direct = start.y === end.y ? [start, end] : [start, { x: mid, y: start.y }, { x: mid, y: end.y }, end];
    const inWay = others.filter((b) => hits(direct, b));
    if (inWay.length === 0) return direct;
    // Around what is in the way: through a channel above or below it, whichever is nearer.
    const between = others.filter((b) => b.x + b.w > start.x + 14 && b.x < end.x - 14);
    const above = Math.min(...between.map((b) => b.y), from.y, to.y) - 18;
    const below = Math.max(...between.map((b) => b.y + b.h), from.y + from.h, to.y + to.h) + 18;
    const level = (start.y + end.y) / 2;
    const channel = Math.abs(level - above) <= Math.abs(below - level) ? above : below;
    return [start, { x: start.x + 14, y: start.y }, { x: start.x + 14, y: channel }, { x: end.x - 14, y: channel }, { x: end.x - 14, y: end.y }, end];
  }
  const out = start.x + 14;
  const back = end.x - 14;
  const below = Math.max(from.y + from.h, to.y + to.h) + 18;
  return [start, { x: out, y: start.y }, { x: out, y: below }, { x: back, y: below }, { x: back, y: end.y }, end];
}

const same = (a: Box, b: Box) => a.x === b.x && a.y === b.y && a.w === b.w && a.h === b.h;

/** Whether a route passes over a box. */
function hits(points: readonly Point[], box: Box): boolean {
  return points.slice(1).some((p, i) => {
    const q = points[i]!;
    return Math.max(p.x, q.x) > box.x && Math.min(p.x, q.x) < box.x + box.w && Math.max(p.y, q.y) > box.y && Math.min(p.y, q.y) < box.y + box.h;
  });
}

/** An SVG path through the points. */
export function routePath(points: readonly Point[]): string {
  const fmt = (n: number) => String(Math.round(n * 10) / 10);
  return points.map((p, i) => `${i === 0 ? 'M' : 'L'}${fmt(p.x)} ${fmt(p.y)}`).join(' ');
}

/** The point halfway along a route, where its label goes. */
export function routeMiddle(points: readonly Point[]): Point {
  const lengths = points.slice(1).map((p, i) => Math.abs(p.x - points[i]!.x) + Math.abs(p.y - points[i]!.y));
  let rest = lengths.reduce((a, b) => a + b, 0) / 2;
  for (let i = 0; i < lengths.length; i += 1) {
    const a = points[i]!;
    const b = points[i + 1]!;
    const len = lengths[i]!;
    if (rest <= len && len > 0) {
      const t = rest / len;
      return { x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t };
    }
    rest -= len;
  }
  return points[0] ?? { x: 0, y: 0 };
}
