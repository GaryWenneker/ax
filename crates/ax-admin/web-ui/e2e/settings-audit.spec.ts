import { expect, test, type Page } from '@playwright/test';

// Settings audit: every section of Settings opens for an admin and shows no error.
// Run on its own: AX_E2E_PLAYWRIGHT_ARGS="e2e/settings-audit.spec.ts" tools/ax-admin-e2e.sh AX AX_ADMIN
const env = (name: string): string => {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is not set; run tools/ax-admin-e2e.sh`);
  return value;
};
const ALPHA = env('AX_E2E_ALPHA_URL');
const ADMIN_KEY = env('AX_E2E_ADMIN_KEY');

const nav = (page: Page) => page.getByRole('navigation', { name: 'Main navigation' });

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => window.localStorage.setItem('ax-admin:mode', 'pro'));
});

test.setTimeout(180_000);

test('settings: every section opens without an error for an admin', async ({ page }) => {
  await page.goto('/');
  const fresh = page.getByTestId('connect-screen');
  await expect(fresh.or(nav(page))).toBeVisible();
  if (!(await fresh.isVisible())) {
    await page.getByRole('button', { name: 'Connections', exact: true }).click();
    await page.getByRole('dialog', { name: 'Connections' }).getByRole('button', { name: 'Add connection' }).click();
  }
  await page.getByLabel('Address').fill(ALPHA);
  await page.getByRole('textbox', { name: 'API key' }).fill(ADMIN_KEY);
  await page.getByLabel(/^Name/).fill('Audit');
  const first = await fresh.isVisible();
  await page.getByRole('button', { name: first ? 'Connect' : 'Save and connect', exact: true }).click();
  await expect(page.getByTestId('active-name')).toHaveText('Audit', { timeout: 20_000 });
  if (!first) await page.keyboard.press('Escape');

  await page.goto('/#/system/settings');
  const sections = page.getByRole('navigation', { name: 'Settings sections' });
  await expect(sections.getByRole('button').first()).toBeVisible();
  const names = await sections.getByRole('button').allInnerTexts();
  const problems: string[] = [];
  for (const raw of names) {
    const name = raw.trim().split('\n')[0] ?? '';
    await sections.getByRole('button', { name, exact: true }).click();
    await page.waitForTimeout(1500);
    const errors = page.locator('.stg-banner--error, .stg-row-problem, .stg-savebar-failure');
    for (const text of await errors.allInnerTexts()) problems.push(`${name}: ${text.trim()}`);
    const dir = process.env.AX_E2E_SCREENSHOTS;
    if (dir) await page.screenshot({ path: `${dir}/audit-${name.replace(/[^a-z0-9]+/gi, '-').toLowerCase()}.png`, fullPage: true });
  }
  console.log(`SETTINGS-AUDIT sections=${names.length}\n${problems.join('\n') || 'no problems'}`);
  expect(problems).toEqual([]);
});
