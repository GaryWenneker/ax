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
  // Slow and smooth: a lap of at least 1.5 s on a symmetric ease-in-out curve.
  assert.ok(SHEEN_MS >= 1500);
  assert.match(css, /animation: ax-sheen-lap \d+ms cubic-bezier\(0\.37, 0, 0\.63, 1\) forwards;/);
  // Lighter than the frost border on dark; decorative, and on every device (the owner's
  // choice: also with "reduce motion" switched on, as on many phones).
  assert.match(css, /--ax-sheen-light: #e4f4f8;/);
  assert.match(script, /setAttribute\('aria-hidden', 'true'\)/);
  assert.doesNotMatch(script + css, /reduced-motion|reduce\?\.matches/);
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

test('a button can be given the light by another script, for a press whose result shows elsewhere', () => {
  const script = read('src/scripts/button-sheen.ts');
  assert.match(script, /doc\.addEventListener\('ax:sheen', onRequest\)/);
  assert.match(script, /doc\.removeEventListener\('ax:sheen', onRequest\)/);
  // A requested light runs like a pressed one: on every device, not on a disabled button.
  assert.match(script, /const play = \(target: HTMLElement\) => \{\s*if \(target\.matches\(':disabled'\)\) return;/);
  // Phones: choosing a platform copies and closes the menu, so the copy light runs on the main button.
  const download = read('src/scripts/minimal-download.ts');
  assert.match(download, /openPanel\(false\);\s*copyCommand\(selected\);[\s\S]{0,300}main\.dispatchEvent\(new CustomEvent\('ax:sheen', \{ bubbles: true \}\)\)/);
});

test('the main install button gets the amber copy light only when it copies', () => {
  assert.ok(SHEEN_COPY.includes('[data-ax-download]:not([data-ax-action="choose"])'));
  assert.ok(!SHEEN_COPY.split(', ').includes('[data-ax-download]'));
  assert.match(read('src/scripts/minimal-download.ts'), /main\.dataset\.axAction = os \? 'copy' : 'choose';/);
});
