import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { SHEEN_COPY, SHEEN_MS, SHEEN_TARGETS, isLightFill } from '../src/scripts/button-sheen.ts';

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

test('every button on the site gets the light, including links drawn as buttons', () => {
  for (const sel of ['button', '.ax-deploy', '.ax-feature-strip a', '.cg-star', '.pagination-links a', '.sl-link-button', 'summary']) {
    assert.ok(SHEEN_TARGETS.split(', ').includes(sel), sel);
  }
  assert.match(read('src/components/SocialIcons.astro'), /class="cg-star"/);
  assert.match(read('src/components/MinimalHome.astro'), /class="ax-feature-strip"/);
});

test('copy buttons get a bolder lap in a contrasting amber', () => {
  const download = read('src/components/MinimalDownload.astro');
  assert.match(download, /<button class="ax-download-primary" type="button" data-ax-download>/);
  assert.match(download, /<button type="button" data-ax-install-copy>/);
  assert.ok(SHEEN_COPY.includes('[data-ax-download]') && SHEEN_COPY.includes('[data-ax-install-copy]'));
  assert.ok(SHEEN_COPY.includes('.expressive-code .copy button'));
  const css = read('src/styles/button-sheen.css');
  assert.match(css, /\.ax-sheen\[data-tone="copy"\] \{\s*--ax-sheen-light: #ffb02e;\s*inset: -2px;\s*padding: 2px;/);
});

test('on a light fill the light runs white, so it stays visible', () => {
  assert.equal(isLightFill('rgb(136, 192, 208)'), true); // frost accent fill
  assert.equal(isLightFill('rgb(237, 237, 237)'), true);
  assert.equal(isLightFill('rgb(10, 10, 10)'), false);
  assert.equal(isLightFill('rgba(0, 0, 0, 0)'), false);
  assert.equal(isLightFill('rgba(136, 192, 208, 0.1)'), false);
  assert.match(read('src/styles/button-sheen.css'), /\.ax-sheen\[data-surface="fill"\] \{\s*--ax-sheen-light: #ffffff;/);
});
