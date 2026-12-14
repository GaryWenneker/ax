// The halftone dot grid behind the website, the same field as the ax deck
// (https://ax-deck.netlify.app): a round halo of accent dots around one focus
// point, rippled by three slow interference waves. Only the dot grid; the deck's
// violet silk ring is not part of the website.

export type GridVariant = 'hero' | 'page';

export interface Grid {
  spacing: number;
  cols: Float32Array;
  rows: Float32Array;
  /** Base weight per dot, row by row. */
  base: Float32Array;
  /** Largest dot radius. */
  rmax: number;
}

/** Strength of the field: full on the homepage, quieter behind the docs (as on the deck's inner slides). */
export const STRENGTH: Record<GridVariant, number> = { hero: 1, page: 0.45 };

/** Dot opacity for a strength, as on the deck. */
export function gridAlpha(k: number): number {
  return 0.09 + 0.2 * k;
}

/**
 * Focus of the halo, as fractions of the viewport. Landscape: right of centre, as
 * on the deck. Portrait (phones, tablets upright): against the right edge, a little
 * above the middle, so the moving field shows beside and behind the copy instead of
 * hiding under the header.
 */
export function gridFocus(aspect: number): { fx: number; fy: number } {
  return aspect >= 1 ? { fx: 0.78, fy: 0.5 } : { fx: 0.94, fy: 0.42 };
}

/**
 * How far the halo reaches, in pixels, before its weight drops to 0 (two thirds of
 * this length). Landscape: the short side, exactly as on the deck. Portrait: the
 * short side would make the halo a small patch on a phone, so it reaches along the
 * height as well, up to 1.75 times the width.
 */
export function gridReach(w: number, h: number): number {
  return w >= h ? h : Math.min(h, w * 1.75);
}

/**
 * Base weight of the dot at (x, y) pixels: 1 at the focus, falling off over two
 * thirds of the reach. On a landscape screen this is exactly the deck's field; the
 * halo stays round on every screen.
 */
export function gridWeight(x: number, y: number, w: number, h: number): number {
  const { fx, fy } = gridFocus(w / h);
  const dx = x - fx * w;
  const dy = y - fy * h;
  return 1 - (1.5 * Math.sqrt(dx * dx + dy * dy)) / gridReach(w, h);
}

export function buildGrid(w: number, h: number, k = 1): Grid {
  const spacing = Math.max(14, Math.round(w / 96));
  const nx = Math.ceil(w / spacing);
  const ny = Math.ceil(h / spacing);
  const cols = new Float32Array(nx);
  const rows = new Float32Array(ny);
  for (let i = 0; i < nx; i++) cols[i] = spacing / 2 + i * spacing;
  for (let j = 0; j < ny; j++) rows[j] = spacing / 2 + j * spacing;
  const base = new Float32Array(nx * ny);
  for (let j = 0; j < ny; j++) {
    for (let i = 0; i < nx; i++) base[j * nx + i] = gridWeight(cols[i] ?? 0, rows[j] ?? 0, w, h);
  }
  return { spacing, cols, rows, base, rmax: spacing * 0.4 * (0.55 + 0.45 * k) };
}

/**
 * Dot radii at time `t` (seconds), row by row; 0 means no dot. The waves are
 * sin(x·a + t·b) + sin(y·c − t·d) + sin((x + y)·e + t·f), with the last term
 * expanded so every term is one value per column or row.
 */
export function dotRadii(grid: Grid, t: number, out?: Float32Array): Float32Array {
  const { cols, rows, base, rmax } = grid;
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

/**
 * Canvas height for a viewport. Phones grow and shrink the viewport while the
 * browser toolbar slides in and out during scrolling; the canvas keeps the tallest
 * height seen at this width, so scrolling never rebuilds or stretches the grid.
 */
export function stableHeight(width: number, height: number, prev: { width: number; height: number }): number {
  return width === prev.width ? Math.max(height, prev.height) : height;
}

/**
 * Speed of the waves, as a fraction of the deck's. The website moves half again as
 * fast as the deck, on desktop and on phones alike; a slower drift read as sluggish.
 */
export const SPEED = 1.5;

/**
 * The grid always moves, on every device. With "reduce motion" switched on it moves
 * at this fraction of its normal speed instead of standing still.
 */
export const REDUCED_SPEED = 0.5;

/**
 * Longest step (seconds) the waves advance in one frame. A frame that comes late (a
 * busy phone, a tab coming back) moves the pattern at most this far, so it never jumps.
 */
export const MAX_STEP = 0.05;

/** Advance the wave clock by one frame of `dtMs` milliseconds. */
export function advance(t: number, dtMs: number, reduced: boolean): number {
  const step = Math.min(Math.max(dtMs, 0) / 1000, MAX_STEP);
  return t + step * SPEED * (reduced ? REDUCED_SPEED : 1);
}

const TAU = Math.PI * 2;
/** The deck starts its clock at 8 s; so does the website, so both open on the same pattern. */
const T0 = 8;

/** A crest of brighter dots expands across the existing grid as the X forms. */
function drawPulse(ctx: CanvasRenderingContext2D, grid: Grid, mark: DOMRect, phase: number): void {
  const { cols, rows, spacing } = grid;
  const cx = mark.left + mark.width / 2;
  const cy = mark.top + mark.height / 2;
  if (!mark.width || mark.bottom <= 0 || mark.top >= window.innerHeight) return;
  const radius = mark.width * (.23 + 1.65 * phase);
  const band = Math.max(2.2 * spacing, mark.width * .29);
  const reach = radius + band;
  const fade = Math.min(1, phase / .13, (1 - phase) / .48);
  ctx.globalAlpha = .97 * fade;
  ctx.beginPath();
  for (const y of rows) {
    if (Math.abs(y - cy) > reach) continue;
    for (const x of cols) {
      if (Math.abs(x - cx) > reach) continue;
      const d = (Math.hypot(x - cx, y - cy) - radius) / band;
      if (Math.abs(d) >= 1) continue;
      // Fade the left edge before it crosses the headline.
      const edge = Math.min(1, 1.3 + 1.6 * (x - mark.left) / mark.width);
      const r = Math.min(spacing * .32, mark.width * .04) * (1 - d * d) ** 2 * edge;
      if (r < .4) continue;
      ctx.moveTo(x + r, y);
      ctx.arc(x, y, r, 0, TAU);
    }
  }
  ctx.fill();
}

/**
 * Draws the grid on the canvas inside `root` and keeps it moving. Decorative only:
 * slower with reduced motion, paused while the tab is hidden, and recoloured when
 * the docs switch between the dark and the light theme.
 * Returns a function that stops it.
 */
export function mountGridBackdrop(root: HTMLElement): () => void {
  const el = root.querySelector('canvas');
  const ctx = el?.getContext('2d');
  if (!el || !ctx) return () => {};
  const k = STRENGTH[root.dataset.axVariant === 'page' ? 'page' : 'hero'];
  const alpha = gridAlpha(k);
  const readColor = () => getComputedStyle(el).color || '#88c0d0';
  let color = readColor();
  const reduce = window.matchMedia('(prefers-reduced-motion: reduce)');
  const mark = root.dataset.axVariant === 'hero'
    ? document.querySelector<SVGSVGElement>('.ax-hero-mark [data-intro="ai-to-ax"]') : null;
  const tip = mark?.querySelector('.ax-tip');
  // Read the CSS animation's own progress so resizing, tab switches and replay
  // cannot put the pulse out of sync with the lettering.
  let cycle = tip?.getAnimations?.()[0];
  const syncCycle = () => { cycle = tip?.getAnimations?.()[0]; };
  tip?.addEventListener('animationstart', syncCycle);
  let grid = buildGrid(1, 1, k);
  let radii: Float32Array = new Float32Array(0);
  let size = { width: 0, height: 0 };
  let frame = 0;
  let last = -Infinity;
  // The wave clock advances per frame (see `advance`), not with the wall clock.
  let t = T0;

  const draw = (t: number) => {
    const { width: w, height: h } = size;
    radii = dotRadii(grid, t, radii);
    ctx.clearRect(0, 0, w, h);
    ctx.fillStyle = color;
    ctx.globalAlpha = alpha;
    ctx.beginPath();
    const nx = grid.cols.length;
    for (let j = 0; j < grid.rows.length; j++) {
      const y = grid.rows[j] ?? 0;
      for (let i = 0; i < nx; i++) {
        const r = radii[j * nx + i] ?? 0;
        if (r === 0) continue;
        const x = grid.cols[i] ?? 0;
        ctx.moveTo(x + r, y);
        ctx.arc(x, y, r, 0, TAU);
      }
    }
    ctx.fill();
    const progress = cycle?.effect?.getComputedTiming().progress;
    if (mark && !reduce.matches && progress != null && progress > .20 && progress < .41) {
      drawPulse(ctx, grid, mark.getBoundingClientRect(), (progress - .20) / .21);
    }
  };

  const resize = () => {
    const width = Math.max(1, window.innerWidth);
    const height = stableHeight(width, Math.max(1, window.innerHeight), size);
    if (width === size.width && height === size.height) return;
    size = { width, height };
    // Up to 2× so small dots grow and shrink in fine sub-pixel steps; large screens stay
    // within a fixed pixel budget.
    const scale = Math.max(1, Math.min(window.devicePixelRatio || 1, 2, Math.sqrt(3.5e6 / (width * height))));
    el.width = Math.ceil(width * scale);
    el.height = Math.ceil(height * scale);
    el.style.height = `${height}px`;
    ctx.setTransform(scale, 0, 0, scale, 0, 0);
    grid = buildGrid(width, height, k);
    color = readColor();
    draw(t);
  };

  const schedule = () => {
    if (frame === 0 && document.visibilityState === 'visible') frame = requestAnimationFrame(loop);
  };
  const loop = (now: number) => {
    frame = 0;
    // Draw on every display frame (60, 90 or 120 Hz), each a small, even step.
    if (last !== -Infinity) t = advance(t, now - last, reduce.matches);
    last = now;
    draw(t);
    schedule();
  };
  const stop = () => {
    if (frame !== 0) cancelAnimationFrame(frame);
    frame = 0;
  };
  const onChange = () => {
    stop();
    last = -Infinity;
    schedule();
  };
  // The docs' theme switch changes the dot colour (frost on dark, deep frost on light).
  const recolor = new MutationObserver(() => {
    color = readColor();
    draw(t);
  });

  resize();
  schedule();
  window.addEventListener('resize', resize);
  document.addEventListener('visibilitychange', onChange);
  reduce.addEventListener('change', onChange);
  recolor.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
  return () => {
    stop();
    tip?.removeEventListener('animationstart', syncCycle);
    recolor.disconnect();
    window.removeEventListener('resize', resize);
    document.removeEventListener('visibilitychange', onChange);
    reduce.removeEventListener('change', onChange);
  };
}
