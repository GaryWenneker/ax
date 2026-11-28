import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { SHEEN_MS, SHEEN_TARGETS } from '../src/scripts/button-sheen.ts';

const read = (p: string) => readFileSync(new URL(`../${p}`, import.meta.url), 'utf8');

test('a pressed button gets one thin lap of light along its edge, on the homepage and the docs', () => {
  const css = read('src/styles/button-sheen.css');
  const script = read('src/scripts/button-sheen.ts');
  assert.match(read('src/components/MinimalHome.astro'), /<ButtonSheen \/>/);
  assert.match(read('src/components/Header.astro'), /<ButtonSheen \/>/);
  assert.ok(SHEEN_TARGETS.includes('button') && SHEEN_TARGETS.includes('.ax-deploy'));
  // A 1px ring: the gradient shows only in the padding, masked out of the content box.
  assert.match(css, /\.ax-sheen \{[^}]*padding: 1px;[^}]*mask: linear-gradient\(#000 0 0\) content-box exclude/);
  // One lap that ends hidden; the script's timing matches the stylesheet.
  assert.match(css, new RegExp(`animation: ax-sheen-lap ${SHEEN_MS}ms [^;]* forwards;`));
  assert.match(css, /100% \{ --ax-sheen-angle: 360deg; opacity: 0; \}/);
  assert.doesNotMatch(css, /infinite/);
  // Lighter than the frost border on dark; decorative and off with reduced motion.
  assert.match(css, /--ax-sheen-light: #e4f4f8;/);
  assert.match(script, /setAttribute\('aria-hidden', 'true'\)/);
  assert.match(script, /if \(reduce\?\.matches\) return;/);
  assert.match(css, /@media \(prefers-reduced-motion: reduce\) \{\s*\.ax-sheen \{\s*display: none;/);
});
