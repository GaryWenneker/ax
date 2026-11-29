import { useEffect, useRef } from 'react';
import { accentStore } from '../accent';
import { buildGrid, dotRadii } from '../gridBackdrop';
import { themeStore } from '../theme';

const TAU = Math.PI * 2;
/** The grid breathes slowly; 30 redraws a second is plenty. */
const FRAME_MS = 1000 / 30;

/**
 * The website's halftone grid in the accent color, behind every screen. Decorative only:
 * hidden from assistive technology, still with reduced motion, paused while
 * the tab is hidden.
 */
export default function GridBackdrop() {
  const canvas = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    const el = canvas.current;
    const ctx = el?.getContext('2d');
    if (!el || !ctx) return undefined;
    const readColor = () => getComputedStyle(el).getPropertyValue('--admin-grid-dot').trim() || 'currentColor';
    let color = readColor();
    const reduce = window.matchMedia('(prefers-reduced-motion: reduce)');
    let grid = buildGrid(1, 1);
    let radii: Float32Array = new Float32Array(0);
    let w = 1;
    let h = 1;
    let frame = 0;
    let last = -Infinity;
    const start = performance.now();

    const draw = (t: number) => {
      radii = dotRadii(grid, t, radii);
      ctx.clearRect(0, 0, w, h);
      ctx.fillStyle = color;
      ctx.globalAlpha = 0.26;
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
    };

    const resize = () => {
      w = Math.max(1, window.innerWidth);
      h = Math.max(1, window.innerHeight);
      // Round dots stay crisp at 1–1.5×.
      const scale = Math.max(1, Math.min(window.devicePixelRatio || 1, 1.5, Math.sqrt(3e6 / (w * h))));
      el.width = Math.ceil(w * scale);
      el.height = Math.ceil(h * scale);
      ctx.setTransform(scale, 0, 0, scale, 0, 0);
      grid = buildGrid(w, h);
      draw((performance.now() - start) / 1000);
    };

    const loop = (now: number) => {
      frame = 0;
      if (now - last >= FRAME_MS) {
        last = now;
        draw((now - start) / 1000);
      }
      schedule();
    };
    const schedule = () => {
      if (frame === 0 && !reduce.matches && document.visibilityState === 'visible') frame = requestAnimationFrame(loop);
    };
    const stop = () => {
      if (frame !== 0) cancelAnimationFrame(frame);
      frame = 0;
    };
    const onChange = () => {
      stop();
      schedule();
    };

    // Another accent: the dots take it at once, also when they stand still.
    const recolor = () => {
      color = readColor();
      draw((performance.now() - start) / 1000);
    };
    const offAccent = accentStore.subscribe(recolor);
    // Another theme changes the accent shade as well.
    const offTheme = themeStore.subscribe(recolor);

    resize();
    schedule();
    window.addEventListener('resize', resize);
    document.addEventListener('visibilitychange', onChange);
    reduce.addEventListener('change', onChange);
    return () => {
      stop();
      offAccent();
      offTheme();
      window.removeEventListener('resize', resize);
      document.removeEventListener('visibilitychange', onChange);
      reduce.removeEventListener('change', onChange);
    };
  }, []);

  return (
    <div className="admin-backdrop" aria-hidden="true">
      <canvas ref={canvas} className="admin-backdrop-canvas" />
      <div className="admin-backdrop-vignette" />
    </div>
  );
}
