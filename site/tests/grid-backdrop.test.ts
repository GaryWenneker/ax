import assert from 'node:assert/strict';
import { test } from 'node:test';
import * as fs from 'node:fs';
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
  gridReach,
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

test('portrait (phones): a large round halo along the right edge, not hidden under the header', () => {
  const [w, h] = [390, 844];
  const { fx, fy } = gridFocus(w / h);
  assert.deepEqual({ fx, fy }, { fx: 0.94, fy: 0.42 });
  assert.equal(gridWeight(fx * w, fy * h, w, h), 1);
  // Round: the same weight at the same pixel distance across and down.
  assert.ok(Math.abs(gridWeight(fx * w - 100, fy * h, w, h) - gridWeight(fx * w, fy * h + 100, w, h)) < 1e-9);
  // It reaches along the height, not just across the narrow width.
  assert.equal(gridReach(w, h), w * 1.75);
  assert.equal(gridReach(1600, 900), 900, 'landscape keeps the deck field');
  // The right edge carries dots from below the header to the bottom quarter.
  for (const y of [0.12, 0.3, 0.5, 0.7, 0.8]) assert.ok(gridWeight(0.95 * w, y * h, w, h) > 0.2, `right edge at ${y}`);
  // Most of the screen can show a dot at a wave peak (the waves add at most 0.6), and the
  // strongest dots stay out of the left third, where the lines start.
  const grid = buildGrid(w, h);
  const nx = grid.cols.length;
  let canShow = 0;
  let strongLeft = 0;
  for (let j = 0; j < grid.rows.length; j++) {
    for (let i = 0; i < nx; i++) {
      const base = grid.base[j * nx + i] ?? 0;
      if (base + 0.6 > 0.04) canShow++;
      if (base > 0.5 && (grid.cols[i] ?? 0) < w / 3) strongLeft++;
    }
  }
  assert.ok(canShow / grid.base.length > 0.6, `share ${canShow / grid.base.length}`);
  assert.equal(strongLeft, 0);
});

test('an upright tablet gets the same field as a phone, a landscape phone the deck field', () => {
  assert.deepEqual(gridFocus(768 / 1024), gridFocus(390 / 844));
  assert.equal(gridReach(768, 1024), 1024);
  assert.deepEqual(gridFocus(844 / 390), { fx: 0.78, fy: 0.5 });
  assert.equal(gridReach(844, 390), 390);
});

test('on an upright screen the veil leaves the right edge open, and text over the dots stays readable', () => {
  const { readFileSync } = fs;
  const css = readFileSync(new URL('../src/styles/grid-backdrop.css', import.meta.url), 'utf8');
  const home = readFileSync(new URL('../src/styles/minimal-home.css', import.meta.url), 'utf8');
  const portrait = css.match(/@media \(orientation: portrait\) \{\s*\.ax-grid-veil \{([^}]*)\}/)?.[1] ?? '';
  const stops = [...portrait.matchAll(/linear-gradient\(90deg, ([^)]*\)[^)]*\)[^)]*\)[^)]*)\)/g)][0]?.[1] ?? '';
  const alphas = [...stops.matchAll(/\/ ([\d.]+)\)/g)].map((m) => Number(m[1]));
  assert.equal(alphas.length, 3, portrait);
  assert.ok(alphas[0]! > alphas[2]!, 'darker where the lines start');
  // The docs keep their own, darker veil: it is more specific than the portrait rule.
  assert.match(css, /\.ax-grid\[data-ax-variant="page"\] \.ax-grid-veil \{/);

  // Worst case: a full dot pixel at the open right edge, under the thinnest veil.
  const hex = (h: string) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));
  const over = (top: number[], a: number, under: number[]) => top.map((c, i) => a * c + (1 - a) * (under[i] ?? 0));
  const lum = (rgb: number[]) => {
    const [r, g, b] = rgb.map((v) => { const c = v / 255; return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4; });
    return 0.2126 * r! + 0.7152 * g! + 0.0722 * b!;
  };
  const ratio = (a: number[], b: number[]) => { const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p); return (x! + 0.05) / (y! + 0.05); };
  const color = (name: string) => hex(home.match(new RegExp(`--ax-${name}: (#[0-9a-f]{6});`))?.[1] ?? '#000000');
  const bg = color('bg');
  const dot = over(hex(css.match(/\.ax-grid-canvas \{[^}]*color: (#[0-9a-f]{6});/)?.[1] ?? '#000000'), gridAlpha(STRENGTH.hero), bg);
  const behind = over(bg, Math.min(...alphas), dot);
  assert.ok(ratio(color('muted'), behind) >= 4.5, `body copy ${ratio(color('muted'), behind)}`);
  assert.ok(ratio(color('ink'), behind) >= 7, `headings ${ratio(color('ink'), behind)}`);
  assert.ok(ratio(color('dim'), behind) >= 3, `small print ${ratio(color('dim'), behind)}`);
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

test('the waves move half again as fast as the deck in small, even steps and never jump', () => {
  assert.equal(SPEED, 1.5, 'half again as fast as the deck, on desktop and phones');
  // One 60 Hz frame moves the clock one deck step.
  assert.ok(Math.abs(advance(8, 1000 / 60, false) - (8 + SPEED / 60)) < 1e-12);
  // Reduced motion: half of that again.
  assert.ok(Math.abs(advance(8, 1000 / 60, true) - (8 + (SPEED * REDUCED_SPEED) / 60)) < 1e-12);
  // A late frame (a busy phone, a tab coming back) is capped, so the pattern does not jump.
  assert.equal(advance(8, 5000, false), 8 + MAX_STEP * SPEED);
  assert.equal(advance(8, -3, false), 8);
});

test('the grid visibly moves on a desktop and on a phone, but never jumps between frames', () => {
  for (const [w, h] of [[1440, 900], [390, 844]] as const) {
    const grid = buildGrid(w, h);
    // One second of motion at normal speed, starting where the page starts.
    const a = dotRadii(grid, 8).slice();
    const b = dotRadii(grid, 8 + SPEED).slice();
    let lit = 0, moved = 0, sum = 0;
    for (let i = 0; i < a.length; i++) {
      if (!a[i] && !b[i]) continue;
      lit++;
      const d = Math.abs((a[i] ?? 0) - (b[i] ?? 0));
      sum += d;
      if (d > 0.5) moved++;
    }
    assert.ok(sum / lit > 0.4, `${w}x${h}: a dot changes ${(sum / lit).toFixed(2)} px a second on average`);
    assert.ok(moved / lit > 0.3, `${w}x${h}: ${(100 * moved / lit).toFixed(0)}% of the dots change visibly each second`);
    // One 60 Hz frame changes no dot by more than a tenth of a pixel.
    const c = dotRadii(grid, advance(8, 1000 / 60, false));
    for (let i = 0; i < a.length; i++) assert.ok(Math.abs((a[i] ?? 0) - (c[i] ?? 0)) < 0.1 || !a[i] || !c[i]);
  }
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
