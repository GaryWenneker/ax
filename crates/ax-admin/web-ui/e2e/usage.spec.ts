import { realpathSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
import { expect, test, type Page } from '@playwright/test';

// Usage: every figure of a period is totalled by ax over the whole period.
// Run on its own: AX_E2E_PLAYWRIGHT_ARGS="e2e/usage.spec.ts" tools/ax-admin-e2e.sh AX AX_ADMIN
// The call log gets one graph answer two days ago behind 600 newer calls that
// save nothing: a page that added up the latest 500 calls said "0 tokens saved".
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
  await page.getByLabel(/^Name/).fill('Alpha usage');
  if (await fresh.isVisible()) {
    await page.getByRole('button', { name: 'Connect', exact: true }).click();
  } else {
    await page.getByRole('button', { name: 'Save and connect' }).click();
    const dialog = page.getByRole('dialog', { name: 'Connections' });
    await expect(dialog.getByRole('option', { selected: true })).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(dialog).toBeHidden();
  }
  await expect(page.getByTestId('active-name')).toHaveText('Alpha usage');
}

function seedCalls() {
  const project = realpathSync(ALPHA_DIR);
  const db = new DatabaseSync(USAGE_DB, { timeout: 15_000 });
  const now = Date.now();
  const insert = db.prepare(
    `INSERT INTO mcp_call_log (tool, project, response_chars, response_tokens_est, counterfactual_files, counterfactual_tokens_est,
       tokens_saved_est, duration_ms, ok, savings_eligible, created_at, transport)
     VALUES (?, ?, ?, ?, ?, ?, ?, 5, 1, ?, ?, 'mcp')`,
  );
  insert.run('ax_explore', project, 6_724, 1_681, 8, 88_102, 86_421, 1, now - 2 * 24 * 3600_000);
  for (let i = 0; i < 600; i += 1) insert.run('ax_sessions', project, 400, 100, null, null, null, 0, now - 3600_000 + i * 1000);
  db.close();
}

test('a period is totalled over every call, with the formulas behind it', async ({ page }) => {
  seedCalls();
  await connectAdmin(page);
  await page.goto('/#/activity/usage');
  const usage = frame(page);
  await expect(usage.getByRole('heading', { name: 'Usage', exact: true })).toBeVisible();

  await usage.getByRole('radio', { name: 'Last 500 calls' }).click();
  await expect(usage.getByText(/Latest 500 calls, from/)).toBeVisible({ timeout: 30_000 });

  await usage.getByRole('radio', { name: '7 days' }).click();
  await expect(usage.getByText(/7 days: all \d[\d,.]* calls, from/)).toBeVisible({ timeout: 30_000 });
  const saved = usage.locator('.env-tile').filter({ hasText: 'tokens saved' });
  await expect(saved).toContainText('86k');
  await expect(saved).toContainText('98% of 88k without ax');
  await expect(usage.getByText('Only the latest')).toHaveCount(0);
  await expect(usage.getByRole('row', { name: /ax_explore/ })).toContainText('86k');
  await expect(usage.getByText(/All \d[\d,.]* calls in this period, by tool/)).toBeVisible();

  await expect(usage.locator('.env-tile').filter({ has: page.locator('.env-tile-label', { hasText: /^calls that save$/ }) })).toContainText('<1%');
  const dir = process.env.AX_E2E_SCREENSHOTS;
  if (dir) await page.screenshot({ path: `${dir}/ax-admin-page-activity-usage.png` });
  await usage.getByText('How these figures are calculated').click();
  await expect(usage.getByText(/cache read × cache-read price/)).toBeVisible();
  if (dir) await page.screenshot({ path: `${dir}/ax-admin-detail-usage-formulas.png` });

  await usage.getByRole('button', { name: 'Edit budget' }).click();
  const dialog = page.getByRole('dialog', { name: 'Edit budget' });
  await expect(dialog.getByRole('radio', { name: 'Subscription' })).toBeVisible();
  await expect(dialog.getByRole('radio', { name: 'API, per token' })).toBeVisible();
  await page.keyboard.press('Escape');
});
