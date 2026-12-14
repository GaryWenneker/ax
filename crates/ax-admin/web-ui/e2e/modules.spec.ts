import { readFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';

// Agent orchestration as an optional module (docs/specs/agent-orchestration-overhaul/SPEC-02.md).
// Run on its own: AX_E2E_PLAYWRIGHT_ARGS="e2e/modules.spec.ts" tools/ax-admin-e2e.sh AX AX_ADMIN
// It starts from an empty ax-admin, like the first steps of admin.spec.ts.
test.describe.configure({ mode: 'serial' });

const env = (name: string): string => {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is not set; run tools/ax-admin-e2e.sh`);
  return value;
};
const ALPHA = env('AX_E2E_ALPHA_URL');
const ALPHA_DIR = env('AX_E2E_ALPHA_DIR');
const ADMIN_KEY = env('AX_E2E_ADMIN_KEY');
const OVERVIEW = 'Between the agent, the codebase and the organisation.';
const MODULE_PAGES = ['Schedules', 'Workflows', 'Runs', 'Workers', 'Vendors'];

const nav = (page: Page) => page.getByRole('navigation', { name: 'Main navigation' });
const machineConfig = () => join(homedir(), '.ax', 'config.json');
const orchestrationCalls = (page: Page) => page.evaluate(
  () => performance.getEntriesByType('resource').filter((e) => e.name.endsWith('/tools/ax_orchestration')).length,
);
/** The orchestration tables in alpha's database, read without ax. */
const orchestrationTables = () => Number(execFileSync('python3', ['-I', '-c',
  "import sqlite3,sys;c=sqlite3.connect(sys.argv[1]);print(c.execute(\"select count(*) from sqlite_master where type='table' and name like 'orch_%'\").fetchone()[0])",
  join(ALPHA_DIR, '.ax', 'ax.db')]).toString().trim());

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => window.localStorage.setItem('ax-admin:mode', 'hardcore'));
});

/** Connects alpha with the admin key, on an empty ax-admin or next to saved connections. */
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
  await page.getByLabel(/^Name/).fill('Alpha modules');
  if (await fresh.isVisible()) {
    await page.getByRole('button', { name: 'Connect', exact: true }).click();
  } else {
    await page.getByRole('button', { name: 'Save and connect' }).click();
    await page.keyboard.press('Escape');
  }
  await expect(page.getByTestId('active-name')).toHaveText('Alpha modules');
}

test('the module is off by default: no navigation, no route, no calls and no tables', async ({ page }) => {
  await connectAdmin(page);
  await page.goto('/#/overview');
  await expect(page.getByRole('heading', { name: OVERVIEW, level: 1 })).toBeVisible();
  for (const name of MODULE_PAGES) {
    await expect(nav(page).getByRole('link', { name, exact: true })).toHaveCount(0);
  }
  // The policy Agents page (definitions) is no part of the module and stays.
  await expect(nav(page).getByRole('link', { name: 'Agents', exact: true })).toHaveCount(1);
  // A direct address opens the first page instead.
  await page.goto('/#/agents/runs');
  await expect(page.getByRole('heading', { name: OVERVIEW, level: 1 })).toBeVisible();
  await page.goto('/#/agents/workflows');
  await expect(page.getByRole('heading', { name: OVERVIEW, level: 1 })).toBeVisible();
  // One call reads the module state; nothing polls it.
  await page.reload();
  await expect(page.getByRole('heading', { name: OVERVIEW, level: 1 })).toBeVisible();
  await expect.poll(() => orchestrationCalls(page)).toBe(1);
  await page.waitForTimeout(6000);
  expect(await orchestrationCalls(page)).toBe(1);
  expect(orchestrationTables()).toBe(0);
});

test('switched on under Settings > Optional modules, the pages appear without a reload', async ({ page }) => {
  await page.goto('/#/system/settings');
  const sections = page.getByRole('navigation', { name: 'Settings sections' });
  await sections.getByRole('button', { name: 'Optional modules' }).click();
  await expect(page.getByTestId('module-orchestration')).toContainText('Agent orchestration is off');
  const row = page.locator('[data-setting="orchestration.enabled"]');
  await expect(row).toContainText('whole machine');
  await row.getByRole('switch', { name: 'Agent orchestration' }).click();
  const limit = page.locator('[data-setting="orchestration.maxConcurrency"]').getByRole('spinbutton');
  await limit.fill('3');
  const bar = page.getByRole('region', { name: 'Unsaved changes' });
  await expect(bar).toContainText('2 unsaved changes');
  await bar.getByRole('button', { name: 'Save changes' }).click();
  await expect(page.getByTestId('module-orchestration')).toContainText('Agent orchestration is on');
  for (const name of MODULE_PAGES) {
    await expect(nav(page).getByRole('link', { name, exact: true })).toHaveCount(1);
  }
  const saved = JSON.parse(readFileSync(machineConfig(), 'utf8'));
  expect(saved.orchestration.enabled).toBe(true);
  expect(saved.orchestration.maxConcurrency).toBe(3);
  expect(saved.orchestration.enabledAt).toBeGreaterThan(0);
  await nav(page).getByRole('link', { name: 'Runs', exact: true }).click();
  await expect(page).toHaveURL(/#\/agents\/runs$/);
  // The master switch is on the Settings page only.
  await expect(page.getByRole('switch', { name: 'Agent orchestration' })).toHaveCount(0);
});

test('switching it off asks first, hides the pages again and stops their calls', async ({ page }) => {
  await page.goto('/#/agents/runs');
  await expect(nav(page).getByRole('link', { name: 'Runs', exact: true })).toHaveCount(1);
  await page.goto('/#/system/settings');
  await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Optional modules' }).click();
  await page.locator('[data-setting="orchestration.enabled"]').getByRole('switch', { name: 'Agent orchestration' }).click();
  await page.getByRole('region', { name: 'Unsaved changes' }).getByRole('button', { name: 'Save changes' }).click();
  const ask = page.getByRole('dialog', { name: /Switch Agent orchestration off on Alpha modules/ });
  await expect(ask).toContainText('kept');
  await ask.getByRole('button', { name: 'Switch off' }).click();
  await expect(page.getByTestId('module-orchestration')).toContainText('Agent orchestration is off');
  for (const name of MODULE_PAGES) {
    await expect(nav(page).getByRole('link', { name, exact: true })).toHaveCount(0);
  }
  const saved = JSON.parse(readFileSync(machineConfig(), 'utf8'));
  expect(saved.orchestration.enabled).toBe(false);
  expect(saved.orchestration.maxConcurrency).toBe(3);
  // The Runs page, visited before, is unmounted: no call reaches the server any more.
  const before = await orchestrationCalls(page);
  await page.waitForTimeout(6000);
  expect(await orchestrationCalls(page)).toBe(before);
  await page.goto('/#/agents/runs');
  await expect(page.getByRole('heading', { name: OVERVIEW, level: 1 })).toBeVisible();
});
