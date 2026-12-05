import { hollowWidth, isHollow, shapeFor, shapeSvgPath } from './nodeShapes';

/** The canvas shape of a node kind, as a small legend glyph. */
export default function KindGlyph({ kind, color = 'currentColor', size = 12 }: { kind: string; color?: string; size?: number }) {
  const shape = shapeFor(kind);
  const hollow = isHollow(shape);
  // Domains draw at a fixed 26×16; the others at radius 4.5 in a 12-unit box.
  const r = 4.5;
  const view = shape === 'roundRect' ? '-14 -14 28 28' : '-6.5 -6.5 13 13';
  return (
    <svg className="graph-kind-glyph" width={size} height={size} viewBox={view} aria-hidden="true">
      <path
        d={shapeSvgPath(shape, 0, 0, r)}
        fill={hollow ? 'none' : color}
        stroke={hollow ? color : 'none'}
        strokeWidth={hollow ? hollowWidth(r) : 0}
        strokeLinejoin="round"
      />
    </svg>
  );
}
