import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {test} from 'node:test';

const css = readFileSync(new URL('../styles/21-calm-lists.css', import.meta.url), 'utf8');
// useLive imports browser-only modules, so its constant is read from the source.
const GLOW_MS = Number(readFileSync(new URL('./useLive.ts', import.meta.url), 'utf8').match(/export const GLOW_MS = (\d+);/)?.[1]);
const ROW = '.mcp-trace-calm .mcp-trace-row.live-new:not(.page-item--selected)';

test('a new Logging row is tinted for exactly the glow time', () => {
  const rule = css.match(/\.mcp-trace-calm \.mcp-trace-row\.live-new:not\(\.page-item--selected\) \{\s*animation: live-new-tint ([\d.]+)s ease-out 1 both;/);
  assert.ok(rule, 'tint rule missing');
  assert.equal(Number(rule[1]) * 1000, GLOW_MS);
  assert.match(css, /@keyframes live-new-tint \{[^}]*box-shadow: inset[^}]*\}\s*100% \{ box-shadow: inset 0 0 0 100vmax transparent; \}/);
});

test('reduced motion keeps a static tint and no animation', () => {
  const block = css.slice(css.indexOf('@keyframes live-new-tint'));
  const reduced = block.match(/@media \(prefers-reduced-motion: reduce\) \{([\s\S]*?)\n\}/)?.[1] ?? '';
  assert.ok(reduced.includes(ROW));
  assert.match(reduced, /animation: none;/);
  assert.match(reduced, /box-shadow: inset 0 0 0 100vmax color-mix/);
});

test('the tint adds no inset stripe to the row', () => {
  const block = css.slice(css.indexOf('@keyframes live-new-tint'), css.indexOf('/* Context of one call'));
  assert.doesNotMatch(block, /border-left|inset [1-9]\d*px 0/);
});
