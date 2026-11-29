import { expect, test, type Page } from '@playwright/test';

import { emptyQualitySnapshot } from '../src/lib/mcpQuality';
import { baseReply, routeTraceStream } from './fixtures';

const at = (second: number) => new Date(Date.UTC(2026, 10, 29, 8, 0, second)).toISOString();
const CALL = [
  `${at(0)} [ax-mcp] inbound tool=ax_preflight args=${JSON.stringify({ prompt: 'p'.repeat(387) })} session=axs_ctx`,
  `${at(1)} [ax-mcp] internal tool=ax_preflight keys=[inject,text] inject_chars=1200 text_chars=2000 session=axs_ctx`,
  `${at(2)} [ax-mcp] outbound tool=ax_preflight mode=lean text_chars=2000 structured=true structured_chars=400 duration_ms=12 session=axs_ctx`,
];
const LIVE = `${at(9)} [ax-mcp] inbound tool=ax_search args={"query":"arrived live"} session=axs_ctx`;
const TINTED = '.mcp-trace-row.live-new';

async function openLogging(page: Page) {
  await page.route('**/api/**', (route) => {
    const path = new URL(route.request().url()).pathname;
    const json =
      path === '/api/usage/mcp-quality'
        ? { ...emptyQualitySnapshot(), projectLabel: 'Ctx', verbosePresent: true, verboseEnabled: true }
        : path === '/api/usage/mcp-trace/path'
          ? { projectLabel: 'Ctx', projectRoot: '/fixtures/ctx', logDay: '2026-11-29', logExists: true }
          : path === '/api/usage/mcp-trace/chunk'
            ? { ok: true, day: null, lines: [], hasOlder: false }
            : path === '/api/ship/config'
              ? { config: { ship: {}, ui: {} }, sonar: {} }
              : (baseReply(path) ?? {});
    return route.fulfill({ json });
  });
  const stream = await routeTraceStream(page, CALL);
  await page.setViewportSize({ width: 1600, height: 900 });
  await page.goto('/logging');
  await expect(page.locator('.mcp-trace-row--outbound')).toHaveCount(1);
  return stream;
}

test('a call shows what it put into the context, per part', async ({ page, isMobile }) => {
  test.skip(isMobile, 'desktop layout');
  await openLogging(page);
  const outbound = page.locator('.mcp-trace-row--outbound');
  await expect(outbound.locator('.page-item-sub')).toContainText('≈ 700 tokens');
  await expect(page.locator('.mcp-trace-row--inbound .page-item-sub')).not.toContainText('tokens');

  await outbound.locator('.page-item-title').click();
  const context = page.locator('aside.mcp-blade [data-testid="call-context"]');
  await expect(context.locator('.mcp-ctx-total-main')).toHaveText('≈ 700 tokens');
  await expect(context.locator('.mcp-ctx-total-sub')).toHaveText('2,800 characters');
  const rows = await context.locator('.mcp-ctx-part').evaluateAll((items) =>
    items.map((li) => [...li.querySelectorAll('span:not(.mcp-ctx-dot)')].map((s) => s.textContent)),
  );
  expect(rows).toEqual([
    ['Arguments', '100', '14.3%'],
    ['Policy inject', '300', '42.9%'],
    ['Result text', '200', '28.6%'],
    ['Structured content', '100', '14.3%'],
  ]);
  // The bar segments follow the same proportions, and the block fits the blade.
  const widths = await context.locator('.mcp-ctx-seg').evaluateAll((els) => els.map((el) => el.getBoundingClientRect().width));
  expect(widths).toHaveLength(4);
  expect(widths[1] / widths[0]).toBeGreaterThan(2.7);
  expect(widths[1] / widths[0]).toBeLessThan(3.3);
  expect(await context.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
});

test('only a row that arrives live is tinted, and the tint fades', async ({ page, isMobile }) => {
  test.skip(isMobile, 'desktop layout');
  const stream = await openLogging(page);
  await expect(page.locator(TINTED)).toHaveCount(0);

  stream.send([LIVE]);
  const fresh = page.locator(TINTED);
  await expect(fresh).toHaveCount(1);
  await expect(fresh.locator('.page-item-title')).toContainText('arrived live');
  expect(await fresh.evaluate((el) => getComputedStyle(el).animationName)).toBe('live-new-tint');
  await expect(page.locator(TINTED)).toHaveCount(0, { timeout: 6_000 });
});

test('reduced motion shows a still tint instead of the animation', async ({ page, isMobile }) => {
  test.skip(isMobile, 'desktop layout');
  await page.emulateMedia({ reducedMotion: 'reduce' });
  const stream = await openLogging(page);
  stream.send([LIVE]);
  const fresh = page.locator(TINTED);
  await expect(fresh).toHaveCount(1);
  const style = await fresh.evaluate((el) => {
    const cs = getComputedStyle(el);
    return { animation: cs.animationName, shadow: cs.boxShadow };
  });
  expect(style.animation).toBe('none');
  expect(style.shadow).toContain('inset');
});
