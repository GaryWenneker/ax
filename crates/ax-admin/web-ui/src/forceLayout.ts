// A small, deterministic force layout for the Architecture map. No DOM and no
// randomness: the same graph always gets the same picture, so it can be tested.
// Forces: links pull to a rest length, every pair repels, a weak pull to the
// centre keeps islands near, and a collision pass keeps circles apart.

export interface LayoutNode {
  id: string;
  /** Circle radius in layout units. */
  r: number;
}

export interface LayoutLink {
  source: string;
  target: string;
  /** Rest length; defaults to both radii plus a gap. */
  distance?: number;
  /** 0..1; defaults to 0.3. */
  strength?: number;
}

export interface Point {
  x: number;
  y: number;
}

export interface SimNode extends LayoutNode, Point {
  vx: number;
  vy: number;
}

export interface LayoutOptions {
  /** Extra space kept between two circles. */
  padding?: number;
  /** Pull towards the centre, 0..1. */
  gravity?: number;
  maxTicks?: number;
}

const ALPHA_MIN = 0.002;
const ALPHA_DECAY = 1 - ALPHA_MIN ** (1 / 300);
const VELOCITY_DECAY = 0.4;
const GOLDEN = Math.PI * (3 - Math.sqrt(5));

/** Start positions on a sunflower spiral, larger circles nearer the middle. */
export function seedPositions(nodes: readonly LayoutNode[], spacing = 12): Map<string, Point> {
  const order = nodes.map((n, i) => ({ n, i })).sort((a, b) => b.n.r - a.n.r || a.i - b.i);
  const out = new Map<string, Point>();
  order.forEach(({ n }, k) => {
    const radius = spacing * Math.sqrt(k + 0.5);
    out.set(n.id, { x: radius * Math.cos(k * GOLDEN), y: radius * Math.sin(k * GOLDEN) });
  });
  return out;
}

function resolveCollisions(nodes: SimNode[], padding: number, passes: number): number {
  let worst = 0;
  for (let pass = 0; pass < passes; pass++) {
    worst = 0;
    for (let i = 0; i < nodes.length; i++) {
      const a = nodes[i] as SimNode;
      for (let j = i + 1; j < nodes.length; j++) {
        const b = nodes[j] as SimNode;
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        if (dx === 0 && dy === 0) {
          dx = (j - i) * 1e-3;
          dy = (i + 1) * 1e-3;
        }
        const dist = Math.hypot(dx, dy);
        const min = a.r + b.r + padding;
        if (dist >= min) continue;
        const overlap = min - dist;
        worst = Math.max(worst, overlap);
        // The smaller circle moves more, so big communities stay put.
        const share = b.r / (a.r + b.r || 1);
        const ux = dx / dist;
        const uy = dy / dist;
        a.x -= ux * overlap * share;
        a.y -= uy * overlap * share;
        b.x += ux * overlap * (1 - share);
        b.y += uy * overlap * (1 - share);
      }
    }
    if (worst < 0.01) break;
  }
  return worst;
}

export interface Simulation {
  nodes: SimNode[];
  alpha: number;
  /** One step; returns the new alpha. */
  tick: () => number;
  done: () => boolean;
}

export function createSimulation(input: readonly LayoutNode[], links: readonly LayoutLink[], options: LayoutOptions = {}): Simulation {
  const padding = options.padding ?? 8;
  const gravity = options.gravity ?? 0.06;
  const seeds = seedPositions(input);
  const nodes: SimNode[] = input.map((n) => {
    const p = seeds.get(n.id) ?? { x: 0, y: 0 };
    return { id: n.id, r: n.r, x: p.x, y: p.y, vx: 0, vy: 0 };
  });
  const index = new Map(nodes.map((n, i) => [n.id, i]));
  const resolved = links.flatMap((l) => {
    const s = index.get(l.source);
    const t = index.get(l.target);
    if (s === undefined || t === undefined || s === t) return [];
    const a = nodes[s] as SimNode;
    const b = nodes[t] as SimNode;
    return [{ a, b, distance: l.distance ?? a.r + b.r + 60, strength: l.strength ?? 0.3 }];
  });
  // Degree-weighted link strength (as d3 does): a hub is not dragged by every link.
  const degree = new Map<SimNode, number>();
  for (const l of resolved) {
    degree.set(l.a, (degree.get(l.a) ?? 0) + 1);
    degree.set(l.b, (degree.get(l.b) ?? 0) + 1);
  }

  const sim: Simulation = {
    nodes,
    alpha: 1,
    done: () => sim.alpha < ALPHA_MIN,
    tick: () => {
      const alpha = sim.alpha;
      for (const l of resolved) {
        const dx = l.b.x + l.b.vx - l.a.x - l.a.vx || 1e-3;
        const dy = l.b.y + l.b.vy - l.a.y - l.a.vy || 1e-3;
        const dist = Math.hypot(dx, dy);
        const k = ((dist - l.distance) / dist) * alpha * l.strength;
        const da = degree.get(l.a) ?? 1;
        const db = degree.get(l.b) ?? 1;
        const bias = da / (da + db);
        l.b.vx -= dx * k * bias;
        l.b.vy -= dy * k * bias;
        l.a.vx += dx * k * (1 - bias);
        l.a.vy += dy * k * (1 - bias);
      }
      for (let i = 0; i < nodes.length; i++) {
        const a = nodes[i] as SimNode;
        for (let j = i + 1; j < nodes.length; j++) {
          const b = nodes[j] as SimNode;
          const dx = b.x - a.x || (j - i) * 1e-3;
          const dy = b.y - a.y || 1e-3;
          const d2 = Math.max(dx * dx + dy * dy, 25);
          const push = (alpha * 900) / d2;
          const wa = 30 + b.r * b.r * 0.6;
          const wb = 30 + a.r * a.r * 0.6;
          a.vx -= (dx * push * wa) / 100;
          a.vy -= (dy * push * wa) / 100;
          b.vx += (dx * push * wb) / 100;
          b.vy += (dy * push * wb) / 100;
        }
      }
      for (const n of nodes) {
        n.vx -= n.x * gravity * alpha;
        n.vy -= n.y * gravity * alpha;
        n.vx *= 1 - VELOCITY_DECAY;
        n.vy *= 1 - VELOCITY_DECAY;
        n.x += n.vx;
        n.y += n.vy;
      }
      resolveCollisions(nodes, padding, 2);
      sim.alpha = alpha + (0 - alpha) * ALPHA_DECAY;
      return sim.alpha;
    },
  };
  return sim;
}

/** Runs the layout to rest and returns the final positions. */
export function layout(input: readonly LayoutNode[], links: readonly LayoutLink[], options: LayoutOptions = {}): Map<string, Point> {
  const sim = createSimulation(input, links, options);
  const max = options.maxTicks ?? 400;
  for (let i = 0; i < max && !sim.done(); i++) sim.tick();
  resolveCollisions(sim.nodes, options.padding ?? 8, 60);
  return new Map(sim.nodes.map((n) => [n.id, { x: n.x, y: n.y }]));
}

export interface Bounds {
  minX: number;
  minY: number;
  maxX: number;
  maxY: number;
}

export function bounds(nodes: readonly LayoutNode[], positions: ReadonlyMap<string, Point>): Bounds {
  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  for (const n of nodes) {
    const p = positions.get(n.id);
    if (!p) continue;
    minX = Math.min(minX, p.x - n.r);
    minY = Math.min(minY, p.y - n.r);
    maxX = Math.max(maxX, p.x + n.r);
    maxY = Math.max(maxY, p.y + n.r);
  }
  return Number.isFinite(minX) ? { minX, minY, maxX, maxY } : { minX: -1, minY: -1, maxX: 1, maxY: 1 };
}

/** Pan and zoom: screen = layout * k + (x, y). */
export interface View {
  x: number;
  y: number;
  k: number;
}

export const MIN_ZOOM = 0.2;
export const MAX_ZOOM = 4;

const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

/** The view that shows all of `b` inside a `width` x `height` viewport. */
export function fitView(b: Bounds, width: number, height: number, margin = 24): View {
  const w = Math.max(1, b.maxX - b.minX);
  const h = Math.max(1, b.maxY - b.minY);
  const k = clamp(Math.min((width - margin * 2) / w, (height - margin * 2) / h), MIN_ZOOM, 1.6);
  return { k, x: width / 2 - ((b.minX + b.maxX) / 2) * k, y: height / 2 - ((b.minY + b.maxY) / 2) * k };
}

/** Zooms by `factor` keeping the screen point (px, py) still. */
export function zoomAt(view: View, factor: number, px: number, py: number): View {
  const k = clamp(view.k * factor, MIN_ZOOM, MAX_ZOOM);
  const f = k / view.k;
  return { k, x: px - (px - view.x) * f, y: py - (py - view.y) * f };
}

/** Linear blend between two position sets; `t` is eased by the caller. */
export function blend(from: ReadonlyMap<string, Point>, to: ReadonlyMap<string, Point>, t: number): Map<string, Point> {
  const out = new Map<string, Point>();
  for (const [id, end] of to) {
    const start = from.get(id) ?? { x: 0, y: 0 };
    out.set(id, { x: start.x + (end.x - start.x) * t, y: start.y + (end.y - start.y) * t });
  }
  return out;
}

export const easeOutCubic = (t: number) => 1 - (1 - clamp(t, 0, 1)) ** 3;
