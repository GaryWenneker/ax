import fs from 'node:fs';
import path from 'node:path';
import { realpathSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
import { expect, test, type Page } from '@playwright/test';

// Preflight quality: per ax_preflight call, the share of injected items used in the
// same turn, noise and missing context, with a trend, a virtual list and a blade.
// Run on its own (scratch HOME, seeded call log):
//   AX_E2E_ADMIN_PORT=7341 AX_E2E_PLAYWRIGHT_ARGS="e2e/preflight-quality.spec.ts" tools/ax-admin-e2e.sh AX AX_ADMIN
// With AX_PQ_SCREENSHOTS=<folder> it also writes the documentation screenshots.
test.describe.configure({ mode: 'serial' });

const env = (name: string): string => {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is not set; run tools/ax-admin-e2e.sh`);
  return value;
};
const ALPHA = env('AX_E2E_ALPHA_URL');
const ALPHA_DIR = env('AX_E2E_ALPHA_DIR');
const ADMIN_KEY = env('AX_E2E_ADMIN_KEY');
const USAGE_DB = env('AX_USAGE_DB');
const SHOTS = process.env.AX_PQ_SCREENSHOTS ?? '';
const CALLS = 120;

const nav = (page: Page) => page.getByRole('navigation', { name: 'Main navigation' });
const frame = (page: Page) => page.locator('.page-frame:not([hidden])');

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => window.localStorage.setItem('ax-admin:mode', 'pro'));
});

async function connectAdmin(page: Page) {
  await page.goto('/');
  const fresh = page.getByTestId('connect-screen');
  await expect(fresh.or(nav(page))).toBeVisible();
  if (!(await fresh.isVisible())) {
    await page.getByRole('button', { name: 'Connections', exact: true }).click();
    await page.getByRole('dialog', { name: 'Connections' }).getByRole('button', { name: 'Add connection' }).click();
  }
  await page.getByLabel('Address').fill(ALPHA);
  await page.getByRole('textbox', { name: 'API key' }).fill(ADMIN_KEY);
  await page.getByLabel(/^Name/).fill('Alpha quality');
  if (await fresh.isVisible()) {
    await page.getByRole('button', { name: 'Connect', exact: true }).click();
  } else {
    await page.getByRole('button', { name: 'Save and connect' }).click();
    const dialog = page.getByRole('dialog', { name: 'Connections' });
    await expect(dialog.getByRole('option', { selected: true })).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(dialog).toBeHidden();
  }
  await expect(page.getByTestId('active-name')).toHaveText('Alpha quality');
}

const rule = (id: string, body: string) => `### [CRITICAL] ${id}\n\n# ${id}\n\n${body}\n`;

/** A preflight reply of the seeded call `i`, and its item manifest as ax stores it. */
function reply(i: number): { text: string; items: unknown[] } {
  const build = 'Run the build and the tests after every commit. '.repeat(8);
  const docs = 'Document every user-facing change in the same change. '.repeat(6);
  const text = `# Ax context\n\n<ax_policy note="Team rules">\n${rule('build-gate', build)}${rule('docs-with-features', docs)}</ax_policy>\n`
    + `## Relevant memories — ax_recall by ID for full content\n\n- mem_lists${i} [decision] Admin lists are virtual\n\n`
    + `<ax_session_context>\nAlready answered.\n- ax_explore how logs page files=crates/ax-mcp/src/tools.rs id=c_seed${i}\n</ax_session_context>\n`
    + `<ax_chat session=s>Pass the session.</ax_chat>\n`;
  const chars = (s: string) => s.length + 1;
  const items = [
    { k: 'rule', id: 'build-gate', c: chars(rule('build-gate', build)) * 1 },
    { k: 'rule', id: 'docs-with-features', c: chars(rule('docs-with-features', docs)) },
    { k: 'memory', id: `mem_lists${i}`, c: 48 },
    { k: 'ctx', id: `c_seed${i}`, c: 80, f: ['crates/ax-mcp/src/tools.rs'] },
    { k: 'meta', id: 'ax_chat', c: 40 },
  ];
  return { text, items };
}

function seedCalls() {
  const project = realpathSync(ALPHA_DIR);
  const db = new DatabaseSync(USAGE_DB, { timeout: 15_000 });
  try { db.exec('ALTER TABLE mcp_call_log ADD COLUMN inject_items TEXT'); } catch { /* the migration added it */ }
  const now = Date.now();
  const insert = db.prepare(
    `INSERT INTO mcp_call_log (tool, project, response_chars, response_tokens_est, duration_ms, ok, savings_eligible,
       created_at, transport, session_id, request_preview, response_preview, prompt, inject_items)
     VALUES (?, ?, ?, ?, ?, 1, 0, ?, ?, ?, ?, ?, ?, ?)`,
  );
  for (let i = 0; i < CALLS; i += 1) {
    // Oldest first, spread over ten days; two clients so the trend has two series.
    const at = now - (CALLS - i) * 2 * 3600_000;
    const session = `pq-session-${i % 4}`;
    const transport = i % 2 === 0 ? 'mcp' : 'cli';
    const { text, items } = reply(i);
    const prompt = i === 0 ? 'Oldest seeded preflight prompt' : `Seeded preflight prompt ${i}`;
    insert.run('ax_preflight', project, text.length, Math.round(text.length / 4), 150 + i, at, transport, session, JSON.stringify({ prompt }), text, prompt, JSON.stringify(items));
    // The turn: odd calls expand the cache entry; every third call explores something preflight did not give.
    if (i % 2 === 1) insert.run('ax_expand', project, 900, 225, 5, at + 1000, transport, session, JSON.stringify({ id: `c_seed${i}` }), 'body', null, null);
    if (i % 3 === 0) insert.run('ax_explore', project, 4000, 1000, 40, at + 2000, transport, session, JSON.stringify({ query: `retention of the call log ${i}` }), 'answer', null, null);
    if (i % 5 === 0) insert.run('ax_rules', project, 1200, 300, 5, at + 3000, transport, session, JSON.stringify({ name: 'build-gate' }), 'rule', null, null);
  }
  db.close();
}

test('preflight quality: trend, every call in a virtual list, a call in a blade', async ({ page }) => {
  test.setTimeout(120_000);
  seedCalls();
  await connectAdmin(page);
  if (SHOTS) await page.setViewportSize({ width: 1440, height: 900 });

  // The Overview links to it with a small trend tile.
  await page.goto('/#/overview');
  const tile = page.getByTestId('overview-preflight-quality');
  await expect(tile).toBeVisible({ timeout: 30_000 });
  await expect(tile).toContainText('relevance');
  if (SHOTS) {
    fs.mkdirSync(SHOTS, { recursive: true });
    await still(page);
    await tile.locator('xpath=ancestor::article').screenshot({ path: path.join(SHOTS, 'ax-admin-detail-preflight-quality-tile.png') });
  }
  await tile.locator('xpath=ancestor::article').getByRole('button', { name: /Preflight quality/ }).click();

  const pq = frame(page);
  await expect(pq.getByRole('heading', { name: 'Preflight quality', exact: true })).toBeVisible();
  await expect(page).toHaveURL(/#\/activity\/preflight-quality/);
  // It sits next to the call log in the Activity group.
  await expect(nav(page).getByRole('link', { name: 'Preflight quality' }).or(nav(page).getByRole('button', { name: 'Preflight quality' })).first()).toBeVisible();

  // Averages and the trend.
  await expect(pq.getByTestId('pq-avg-relevance')).toContainText('%', { timeout: 30_000 });
  await expect(pq.getByTestId('pq-stats')).toContainText(String(CALLS));
  const chart = pq.getByTestId('pq-trend');
  await expect(chart.locator('path.pq-line')).toHaveCount(2);
  await expect(chart).toContainText('mcp');
  await expect(chart).toContainText('cli');
  await pq.getByRole('radio', { name: 'All', exact: true }).click();
  await expect(chart.locator('path.pq-line')).toHaveCount(1);
  await pq.getByRole('radio', { name: 'Weekly' }).click();
  await expect(chart).toContainText('relevance per week');
  await pq.getByRole('radio', { name: 'Daily' }).click();
  await pq.getByRole('radio', { name: 'By agent' }).click();
  // Every slice of the period is drawn, with its calls as a bar; the line bridges days without a
  // score with a dashed piece; a note under the chart says how many calls have one and why the rest do not.
  await expect(chart.locator('.pq-calls-bar').first()).toBeVisible();
  await expect(pq.getByTestId('pq-trend-note')).toContainText('calls');
  await expect(pq.getByTestId('pq-scored')).toBeVisible();
  await expect(pq.getByTestId('pq-policy')).toBeVisible();
  if (SHOTS) {
    await still(page);
    await pq.locator('.pq-trend-card').screenshot({ path: path.join(SHOTS, 'ax-admin-detail-preflight-trend.png') });
    await pq.getByTestId('pq-stats').screenshot({ path: path.join(SHOTS, 'ax-admin-detail-preflight-stats.png') });
  }

  // On a short window the page scrolls down through the list: the list has no scrollbar of its own.
  const size = page.viewportSize();
  await page.setViewportSize({ width: 1440, height: 640 });
  await page.locator('.content').evaluate((el) => { el.scrollTop = el.scrollHeight; });
  await expect(pq.getByTestId('pq-list')).toBeInViewport();
  expect(await pq.locator('.pq-scroll').evaluate((el) => el.scrollHeight - el.clientHeight)).toBeLessThanOrEqual(1);
  await page.locator('.content').evaluate((el) => { el.scrollTop = 0; });
  if (size) await page.setViewportSize(size);

  // The list: the scrollbar spans every call from the start, only the window is drawn.
  const list = pq.getByTestId('pq-list');
  await expect(list).toHaveAttribute('aria-rowcount', String(CALLS + 1));
  const scroller = page.locator('.content');
  const drawn = await pq.getByTestId('pq-row').count();
  expect(drawn).toBeGreaterThan(0);
  expect(drawn).toBeLessThan(CALLS);
  const { scrollHeight, clientHeight } = await scroller.evaluate((el) => ({ scrollHeight: el.scrollHeight, clientHeight: el.clientHeight }));
  expect(scrollHeight).toBeGreaterThan(CALLS * 30);
  // The emoji card is gone; the prompt test is there.
  expect(await pq.locator('.pq-violations-card').count()).toBe(0);
  await expect(pq.getByTestId('pq-probe')).toBeVisible();
  expect(scrollHeight).toBeGreaterThan(clientHeight * 2);
  await expect(pq.getByText(/load more/i)).toHaveCount(0);
  await expect(pq.getByTestId('pq-row').first()).toContainText(`Seeded preflight prompt ${CALLS - 1}`);
  if (SHOTS) {
    await still(page);
    await page.screenshot({ path: path.join(SHOTS, 'ax-admin-preflight-quality.png') });
  }
  await scroller.evaluate((el) => { el.scrollTop = el.scrollHeight; });
  await expect(pq.getByText('Oldest seeded preflight prompt')).toBeVisible({ timeout: 20_000 });
  // Back up so the 15th newest call (prompt 105) sits in the window.
  await scroller.evaluate((el) => { el.scrollTop = 0; });
  await expect(pq.getByTestId('pq-row').first()).toContainText(`Seeded preflight prompt ${CALLS - 1}`, { timeout: 20_000 });
  const rowHeight = await pq.getByTestId('pq-row').first().evaluate((el) => el.getBoundingClientRect().height);
  const listTop = await list.evaluate((el) => el.getBoundingClientRect().top - (document.querySelector('.content')?.getBoundingClientRect().top ?? 0) + (document.querySelector('.content')?.scrollTop ?? 0));
  await scroller.evaluate((el, at) => { el.scrollTop = at; }, listTop + rowHeight * 12);

  // A call that expanded its cache entry, explored something missing and opened a rule.
  const row = pq.getByTestId('pq-row').filter({ hasText: 'Seeded preflight prompt 105' });
  await expect(row).toBeVisible({ timeout: 20_000 });
  await row.click();
  const blade = page.getByTestId('pq-blade');
  await expect(blade).toBeVisible();
  await expect(page).toHaveURL(/#\/activity\/preflight-quality\/\d+/);
  const items = blade.getByTestId('pq-item');
  await expect(items).toHaveCount(5);
  await expect(blade.locator('[data-testid="pq-item"][data-used="true"]')).toHaveCount(2);
  await expect(blade.locator('[data-testid="pq-item"][data-used="true"]').filter({ hasText: 'c_seed105' })).toContainText('expanded');
  await expect(blade.locator('[data-testid="pq-item"][data-used="true"]').filter({ hasText: 'build-gate' })).toContainText('opened');
  await expect(blade.locator('[data-testid="pq-item"][data-used="false"]').filter({ hasText: 'docs-with-features' })).toContainText('unused');
  await expect(blade.getByTestId('pq-missing')).toContainText('ax_explore');
  await expect(blade.getByTestId('pq-missing')).toContainText('retention of the call log 105');
  await expect(blade.getByText('Relevance 50%')).toBeVisible();
  await expect(blade.locator('pre.hl').first()).toBeVisible();
  if (SHOTS) {
    await still(page);
    await page.screenshot({ path: path.join(SHOTS, 'ax-admin-detail-preflight-quality-blade.png') });
  }

  // The blade links to the calls of the session (the turn's calls are among them).
  await blade.getByTestId('pq-turn-calls').click();
  await expect(page).toHaveURL(/#\/activity\/logs\/pq-session-1/);
});


test('preflight quality: try a prompt shows what ax sends, without a preflight call', async ({ page }) => {
  test.setTimeout(120_000);
  seedCalls();
  await connectAdmin(page);
  if (SHOTS) await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto('/#/activity/preflight-quality');
  const pq = frame(page);
  await expect(pq.getByTestId('pq-list')).toBeVisible({ timeout: 30_000 });
  const before = await pq.getByTestId('pq-list').getAttribute('aria-rowcount');
  // Try a prompt: ax answers with what a new chat would get, and that is no preflight call of the list.
  const probe = pq.getByTestId('pq-probe');
  await probe.getByRole('textbox', { name: 'Prompt to test' }).fill('How does the call log count tokens?');
  await probe.getByTestId('pq-probe-run').click();
  const result = probe.getByTestId('pq-probe-result');
  await expect(result).toBeVisible({ timeout: 60_000 });
  await expect(result.locator('.stat-label').first()).toHaveText('tokens');
  await page.reload();
  await expect(pq.getByTestId('pq-list')).toHaveAttribute('aria-rowcount', before ?? '', { timeout: 30_000 });
  await probe.getByTestId('pq-probe-run').click();
  await expect(result).toBeVisible({ timeout: 60_000 });
  if (SHOTS) {
    await probe.evaluate((el) => el.closest('.card')?.scrollIntoView({ block: 'start' }));
    await still(page);
    await pq.locator('.pq-probe-card').screenshot({ path: path.join(SHOTS, 'ax-admin-detail-preflight-probe.png') });
  }
});

/** Entrance animations (pillar fade-in, blade slide-in) have finished, so a screenshot shows the final frame. */
async function still(page: Page) {
  await page.waitForLoadState('networkidle').catch(() => undefined);
  await page.evaluate(() => Promise.all(document.getAnimations().filter((a) => a.effect?.getComputedTiming().iterations !== Infinity).map((a) => a.finished.catch(() => undefined))));
  await page.waitForTimeout(400);
}
