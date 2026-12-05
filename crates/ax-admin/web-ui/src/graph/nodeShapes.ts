// One shape per node kind, so the map tells a struct from a trait from a test
// without colour. The same geometry draws the canvas nodes and the legend
// glyphs: `traceShape` writes into anything with the canvas path calls, and
// `shapeSvgPath` feeds it a recorder that returns an SVG path.

export type NodeShape =
  | 'circle'
  | 'ring'
  | 'square'
  | 'squareHollow'
  | 'diamond'
  | 'diamondHollow'
  | 'triUp'
  | 'triUpHollow'
  | 'triDown'
  | 'triLeft'
  | 'triRight'
  | 'pentagon'
  | 'pentagonHollow'
  | 'hexagon'
  | 'hexagonHollow'
  | 'octagon'
  | 'star4'
  | 'star4Hollow'
  | 'star5'
  | 'plus'
  | 'cross'
  | 'pill'
  | 'bowtie'
  | 'shield'
  | 'rectWide'
  | 'page'
  | 'chevron'
  | 'roundRect';

/** Node kind (as the index names it) to its shape. Unknown kinds are circles. */
export const KIND_SHAPES: Readonly<Record<string, NodeShape>> = {
  function: 'circle',
  method: 'triUp',
  property: 'triDown',
  field: 'pill',
  parameter: 'triUpHollow',
  variable: 'plus',
  constant: 'cross',
  struct: 'square',
  type_alias: 'squareHollow',
  class: 'pentagon',
  protocol: 'pentagonHollow',
  trait: 'diamond',
  interface: 'diamondHollow',
  module: 'hexagon',
  file: 'hexagonHollow',
  namespace: 'octagon',
  enum: 'star4',
  enum_member: 'star4Hollow',
  component: 'star5',
  import: 'triLeft',
  export: 'triRight',
  route: 'bowtie',
  test: 'shield',
  table: 'rectWide',
  doc: 'page',
  domain: 'roundRect',
  flow: 'chevron',
  step: 'ring',
};

export function shapeFor(kind: string): NodeShape {
  return KIND_SHAPES[kind] ?? 'circle';
}

/** Outline shapes are stroked, not filled. */
export function isHollow(shape: NodeShape): boolean {
  return shape === 'ring' || shape.endsWith('Hollow');
}

/** The subset of the canvas path API the shapes use. */
export interface PathSink {
  moveTo(x: number, y: number): void;
  lineTo(x: number, y: number): void;
  arc(x: number, y: number, r: number, start: number, end: number): void;
  closePath(): void;
}

function poly(p: PathSink, pts: number[]): void {
  p.moveTo(pts[0]!, pts[1]!);
  for (let i = 2; i < pts.length; i += 2) p.lineTo(pts[i]!, pts[i + 1]!);
  p.closePath();
}

/** Regular polygon with `n` corners, first corner at `rot` radians. */
function regular(p: PathSink, x: number, y: number, r: number, n: number, rot: number): void {
  const pts: number[] = [];
  for (let i = 0; i < n; i++) {
    const a = rot + (i * 2 * Math.PI) / n;
    pts.push(x + r * Math.cos(a), y + r * Math.sin(a));
  }
  poly(p, pts);
}

function star(p: PathSink, x: number, y: number, r: number, points: number, inner: number): void {
  const pts: number[] = [];
  for (let i = 0; i < points * 2; i++) {
    const a = -Math.PI / 2 + (i * Math.PI) / points;
    const rr = i % 2 === 0 ? r : r * inner;
    pts.push(x + rr * Math.cos(a), y + rr * Math.sin(a));
  }
  poly(p, pts);
}

const UP = -Math.PI / 2;

/**
 * Trace `shape` centred on (x, y). `r` is the node's radius; each shape is
 * sized so it carries about the weight of a circle of that radius.
 */
export function traceShape(p: PathSink, shape: NodeShape, x: number, y: number, r: number): void {
  const base = shape.replace('Hollow', '');
  switch (base) {
    case 'ring':
    case 'circle':
      p.moveTo(x + r, y);
      p.arc(x, y, r, 0, Math.PI * 2);
      return;
    case 'square': {
      const h = r * 0.9;
      poly(p, [x - h, y - h, x + h, y - h, x + h, y + h, x - h, y + h]);
      return;
    }
    case 'diamond':
      regular(p, x, y, r * 1.2, 4, UP);
      return;
    case 'triUp':
      regular(p, x, y + r * 0.15, r * 1.3, 3, UP);
      return;
    case 'triDown':
      regular(p, x, y - r * 0.15, r * 1.3, 3, Math.PI / 2);
      return;
    case 'triLeft':
      regular(p, x + r * 0.15, y, r * 1.3, 3, Math.PI);
      return;
    case 'triRight':
      regular(p, x - r * 0.15, y, r * 1.3, 3, 0);
      return;
    case 'pentagon':
      regular(p, x, y + r * 0.05, r * 1.1, 5, UP);
      return;
    case 'hexagon':
      regular(p, x, y, r * 1.08, 6, 0);
      return;
    case 'octagon':
      regular(p, x, y, r * 1.05, 8, Math.PI / 8);
      return;
    case 'star4':
      star(p, x, y, r * 1.35, 4, 0.42);
      return;
    case 'star5':
      star(p, x, y + r * 0.08, r * 1.35, 5, 0.48);
      return;
    case 'plus': {
      const a = r * 1.1;
      const b = r * 0.38;
      poly(p, [x - b, y - a, x + b, y - a, x + b, y - b, x + a, y - b, x + a, y + b, x + b, y + b, x + b, y + a, x - b, y + a, x - b, y + b, x - a, y + b, x - a, y - b, x - b, y - b]);
      return;
    }
    case 'cross': {
      // A plus turned 45°.
      const a = r * 1.1;
      const b = r * 0.38;
      const c = Math.SQRT1_2;
      const pts = [-b, -a, b, -a, b, -b, a, -b, a, b, b, b, b, a, -b, a, -b, b, -a, b, -a, -b, -b, -b];
      const out: number[] = [];
      for (let i = 0; i < pts.length; i += 2) {
        const px = pts[i]!;
        const py = pts[i + 1]!;
        out.push(x + (px - py) * c, y + (px + py) * c);
      }
      poly(p, out);
      return;
    }
    case 'pill': {
      const hw = r * 1.25;
      const hh = r * 0.55;
      p.moveTo(x - hw + hh, y - hh);
      p.lineTo(x + hw - hh, y - hh);
      p.arc(x + hw - hh, y, hh, -Math.PI / 2, Math.PI / 2);
      p.lineTo(x - hw + hh, y + hh);
      p.arc(x - hw + hh, y, hh, Math.PI / 2, (Math.PI * 3) / 2);
      p.closePath();
      return;
    }
    case 'bowtie': {
      const a = r * 1.1;
      poly(p, [x - a, y - a, x, y - a * 0.25, x + a, y - a, x + a, y + a, x, y + a * 0.25, x - a, y + a]);
      return;
    }
    case 'shield': {
      const a = r * 0.95;
      poly(p, [x - a, y - a, x + a, y - a, x + a, y + a * 0.1, x, y + a * 1.2, x - a, y + a * 0.1]);
      return;
    }
    case 'rectWide': {
      const hw = r * 1.2;
      const hh = r * 0.7;
      poly(p, [x - hw, y - hh, x + hw, y - hh, x + hw, y + hh, x - hw, y + hh]);
      return;
    }
    case 'page': {
      // Portrait sheet with a folded top-right corner.
      const hw = r * 0.8;
      const hh = r * 1.05;
      const f = r * 0.55;
      poly(p, [x - hw, y - hh, x + hw - f, y - hh, x + hw, y - hh + f, x + hw, y + hh, x - hw, y + hh]);
      return;
    }
    case 'chevron': {
      // Process arrow: a flow runs left to right.
      const hw = r * 1.2;
      const hh = r * 0.8;
      const t = r * 0.6;
      poly(p, [x - hw, y - hh, x + hw - t, y - hh, x + hw, y, x + hw - t, y + hh, x - hw, y + hh, x - hw + t, y]);
      return;
    }
    case 'roundRect': {
      // Wide label plate for a domain; r is ignored so the plate stays even.
      const hw = 13;
      const hh = 8;
      const k = 3;
      p.moveTo(x - hw + k, y - hh);
      p.lineTo(x + hw - k, y - hh);
      p.arc(x + hw - k, y - hh + k, k, -Math.PI / 2, 0);
      p.lineTo(x + hw, y + hh - k);
      p.arc(x + hw - k, y + hh - k, k, 0, Math.PI / 2);
      p.lineTo(x - hw + k, y + hh);
      p.arc(x - hw + k, y + hh - k, k, Math.PI / 2, Math.PI);
      p.lineTo(x - hw, y - hh + k);
      p.arc(x - hw + k, y - hh + k, k, Math.PI, (Math.PI * 3) / 2);
      p.closePath();
      return;
    }
    default:
      p.moveTo(x + r, y);
      p.arc(x, y, r, 0, Math.PI * 2);
  }
}

/** Stroke width for outline shapes, in the same units as `r`. */
export function hollowWidth(r: number): number {
  return Math.max(r * 0.38, 0.6);
}

const fmt = (n: number) => String(Math.round(n * 100) / 100);

/** SVG path data for `shape`, for legend glyphs. */
export function shapeSvgPath(shape: NodeShape, x: number, y: number, r: number): string {
  const d: string[] = [];
  let cx = 0;
  let cy = 0;
  let open = false;
  const sink: PathSink = {
    moveTo(px, py) {
      d.push(`M${fmt(px)} ${fmt(py)}`);
      cx = px;
      cy = py;
      open = true;
    },
    lineTo(px, py) {
      d.push(`L${fmt(px)} ${fmt(py)}`);
      cx = px;
      cy = py;
    },
    arc(ax, ay, ar, start, end) {
      const sx = ax + ar * Math.cos(start);
      const sy = ay + ar * Math.sin(start);
      d.push(open && Math.hypot(sx - cx, sy - cy) < 1e-6 ? '' : `L${fmt(sx)} ${fmt(sy)}`);
      const sweep = end - start;
      // SVG cannot draw a full circle in one arc: split it in two.
      const steps = Math.abs(sweep) >= Math.PI * 2 - 1e-6 ? 2 : 1;
      for (let i = 1; i <= steps; i++) {
        const a = start + (sweep * i) / steps;
        const ex = ax + ar * Math.cos(a);
        const ey = ay + ar * Math.sin(a);
        const large = Math.abs(sweep / steps) > Math.PI ? 1 : 0;
        d.push(`A${fmt(ar)} ${fmt(ar)} 0 ${large} ${sweep > 0 ? 1 : 0} ${fmt(ex)} ${fmt(ey)}`);
        cx = ex;
        cy = ey;
      }
    },
    closePath() {
      d.push('Z');
      open = false;
    },
  };
  traceShape(sink, shape, x, y, r);
  return d.filter(Boolean).join('');
}
