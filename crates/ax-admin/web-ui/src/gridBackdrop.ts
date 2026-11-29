// The halftone dot grid of the Ax website backdrop, without the violet ring:
// lime dots that breathe with slow interference waves. Same weights and waves
// as the site (site/src/scripts/deck-backdrop.ts), kept apart so ax-admin does
// not depend on the site's code.

export interface Grid {
  spacing: number;
  cols: Float32Array;
  rows: Float32Array;
  /** Base weight per dot, row by row. */
  base: Float32Array;
}

/**
 * Grid weight: strongest toward the right edge, calm on the left. On tall
 * (portrait) screens the grid gathers in the top-right corner.
 */
export function gridWeight(fx: number, fy: number, aspect: number): number {
  if (aspect < 1) {
    const dx = fx - 0.95;
    const dy = ((fy - 0.08) / aspect) * 0.55;
    return 1 - Math.sqrt(dx * dx + dy * dy) * 2;
  }
  const dx = (fx - 0.86) * aspect;
  const dy = fy - 0.45;
  return 1 - Math.sqrt(dx * dx + dy * dy) * 1.05;
}

export function buildGrid(w: number, h: number): Grid {
  const spacing = Math.max(14, Math.round(w / 96));
  const nx = Math.ceil(w / spacing);
  const ny = Math.ceil(h / spacing);
  const cols = new Float32Array(nx);
  const rows = new Float32Array(ny);
  for (let i = 0; i < nx; i++) cols[i] = spacing / 2 + i * spacing;
  for (let j = 0; j < ny; j++) rows[j] = spacing / 2 + j * spacing;
  const base = new Float32Array(nx * ny);
  const aspect = w / h;
  for (let j = 0; j < ny; j++) {
    for (let i = 0; i < nx; i++) base[j * nx + i] = gridWeight((cols[i] ?? 0) / w, (rows[j] ?? 0) / h, aspect);
  }
  return { spacing, cols, rows, base };
}

/**
 * Dot radii at time `t` (seconds), row by row; 0 means no dot. The waves are
 * sin(x·a + t·b) + sin(y·c − t·d) + sin((x + y)·e + t·f), with the last term
 * expanded so every term is one value per column or row.
 */
export function dotRadii(grid: Grid, t: number, out?: Float32Array): Float32Array {
  const { cols, rows, base, spacing } = grid;
  const nx = cols.length;
  const ny = rows.length;
  const radii = out && out.length === nx * ny ? out : new Float32Array(nx * ny);
  const sx = new Float32Array(nx);
  const ex = new Float32Array(nx);
  const cx = new Float32Array(nx);
  for (let i = 0; i < nx; i++) {
    const x = cols[i] ?? 0;
    sx[i] = Math.sin(x * 0.011 + t * 0.6);
    ex[i] = Math.sin(x * 0.007 + t * 0.3);
    cx[i] = Math.cos(x * 0.007 + t * 0.3);
  }
  const rmax = spacing * 0.38;
  for (let j = 0; j < ny; j++) {
    const y = rows[j] ?? 0;
    const sy = Math.sin(y * 0.014 - t * 0.45);
    const ey = Math.sin(y * 0.007);
    const cy = Math.cos(y * 0.007);
    const row = j * nx;
    for (let i = 0; i < nx; i++) {
      const v = (base[row + i] ?? 0) + 0.2 * ((sx[i] ?? 0) + sy + (ex[i] ?? 0) * cy + (cx[i] ?? 0) * ey);
      radii[row + i] = v <= 0.04 ? 0 : (v < 1 ? v : 1) * rmax;
    }
  }
  return radii;
}
