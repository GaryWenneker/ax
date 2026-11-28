import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  MAX_STEP,
  REDUCED_SPEED,
  SPEED,
  advance,
  STRENGTH,
  buildGrid,
  dotRadii,
  gridAlpha,
  gridFocus,
  gridWeight,
  stableHeight,
} from '../src/scripts/grid-backdrop.ts';

test('landscape: the halo sits right of centre, exactly as on the deck', () => {
  const [w, h] = [1600, 900];
  assert.deepEqual(gridFocus(w / h), { fx: 0.78, fy: 0.5 });
  assert.equal(gridWeight(0.78 * w, 0.5 * h, w, h), 1);
  // The deck's field: 1 − 1.5 · distance, with x scaled by the aspect ratio.
  const [fx, fy] = [0.6, 0.3];
  const deck = 1 - 1.5 * Math.hypot((fx - 0.78) * (w / h), fy - 0.5);
  assert.ok(Math.abs(gridWeight(fx * w, fy * h, w, h) - deck) < 1e-9);
  assert.ok(gridWeight(0.1 * w, 0.5 * h, w, h) < -0.6);
});

test('portrait (phones): a round halo in the upper right, the copy below stays calm', () => {
  const [w, h] = [390, 844];
  const { fx, fy } = gridFocus(w / h);
  assert.equal(gridWeight(fx * w, fy * h, w, h), 1);
  // Round: the same weight at the same pixel distance across and down.
  assert.ok(Math.abs(gridWeight(fx * w - 100, fy * h, w, h) - gridWeight(fx * w, fy * h + 100, w, h)) < 1e-9);
  // The lower quarter has no dots, whatever the waves do (they add at most 0.6).
  const grid = buildGrid(w, h);
  const nx = grid.cols.length;
  for (let j = 0; j < grid.rows.length; j++) {
    if ((grid.rows[j] ?? 0) < h * 0.75) continue;
    for (let i = 0; i < nx; i++) assert.ok((grid.base[j * nx + i] ?? 0) + 0.6 <= 0.04);
  }
});

test('dots stay inside their cell and the left side stays empty', () => {
  const grid = buildGrid(1600, 900);
  const radii = dotRadii(grid, 11.2);
  const nx = grid.cols.length;
  assert.equal(radii.length, nx * grid.rows.length);
  for (const r of radii) assert.ok(r >= 0 && r <= grid.spacing * 0.4 + 1e-6);
  const leftCols = Math.floor(nx / 10);
  for (let j = 0; j < grid.rows.length; j++) {
    for (let i = 0; i < leftCols; i++) assert.equal(radii[j * nx + i], 0);
  }
  assert.ok(radii.some((r) => r > 0));
});

test('the docs get the quieter field of the deck’s inner slides', () => {
  assert.ok(Math.abs(gridAlpha(STRENGTH.hero) - 0.29) < 1e-9);
  assert.ok(Math.abs(gridAlpha(STRENGTH.page) - 0.18) < 1e-9);
  assert.ok(buildGrid(1600, 900, STRENGTH.page).rmax < buildGrid(1600, 900, STRENGTH.hero).rmax);
});

test('the waves move the dots over time and reuse the output buffer', () => {
  const grid = buildGrid(800, 600);
  const a = dotRadii(grid, 8).slice();
  const buffer = new Float32Array(a.length);
  const b = dotRadii(grid, 9.5, buffer);
  assert.equal(b, buffer);
  assert.notDeepEqual(Array.from(a), Array.from(b));
});

test('a phone toolbar sliding in or out does not rebuild the grid', () => {
  const prev = { width: 390, height: 844 };
  assert.equal(stableHeight(390, 760, prev), 844);
  assert.equal(stableHeight(390, 900, prev), 900);
  // Rotating the phone is a new layout.
  assert.equal(stableHeight(844, 390, prev), 390);
});

test('the waves drift slowly in small, even steps and never jump', () => {
  assert.ok(SPEED <= 0.4, 'slower than the deck');
  // One 60 Hz frame moves the clock a fraction of the deck's step.
  assert.ok(Math.abs(advance(8, 1000 / 60, false) - (8 + SPEED / 60)) < 1e-12);
  // Reduced motion: half of that again.
  assert.ok(Math.abs(advance(8, 1000 / 60, true) - (8 + (SPEED * REDUCED_SPEED) / 60)) < 1e-12);
  // A late frame (a busy phone, a tab coming back) is capped, so the pattern does not jump.
  assert.equal(advance(8, 5000, false), 8 + MAX_STEP * SPEED);
  assert.equal(advance(8, -3, false), 8);
});

test('the homepage and the docs put the grid behind the page, without the ring', async () => {
  const { readFileSync } = await import('node:fs');
  const read = (p: string) => readFileSync(new URL(`../${p}`, import.meta.url), 'utf8');
  const component = read('src/components/GridBackdrop.astro');
  const styles = read('src/styles/grid-backdrop.css');
  const script = read('src/scripts/grid-backdrop.ts');
  assert.match(read('src/components/MinimalHome.astro'), /<GridBackdrop \/>/);
  assert.match(read('src/components/Header.astro'), /<GridBackdrop variant="page" \/>/);
  assert.match(component, /class="ax-grid" data-ax-grid data-ax-variant=\{variant\} aria-hidden="true"/);
  assert.match(component, /mountGridBackdrop\(root\)/);
  assert.match(styles, /\.ax-grid \{[^}]*position: fixed;[^}]*z-index: 0;[^}]*pointer-events: none;/);
  // Shown on the light theme too, in deep frost under a white veil.
  assert.doesNotMatch(styles, /display: none/);
  assert.match(styles, /:root\[data-theme="light"\] \.ax-grid-canvas \{\s*color: #2b6878;/);
  assert.match(script, /attributeFilter: \['data-theme'\]/);
  // Always moving (half speed with reduced motion), paused in a hidden tab, and no violet ring.
  assert.match(script, /if \(frame === 0 && document\.visibilityState === 'visible'\)/);
  assert.match(script, /t = advance\(t, now - last, reduce\.matches\)/);
  assert.equal(REDUCED_SPEED, 0.5);
  assert.doesNotMatch(script + styles + component, /#6d28d9|#7c3aed|#a78bfa|#d946ef|#b9f53b/i);
});
