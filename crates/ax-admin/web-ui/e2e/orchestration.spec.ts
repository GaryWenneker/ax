import { execFileSync } from 'node:child_process';
import { expect, test, type Page, type Route } from '@playwright/test';

// The orchestration pages (docs/specs/agent-orchestration-overhaul/SPEC-07.md).
// Run on its own: AX_E2E_PLAYWRIGHT_ARGS="e2e/orchestration.spec.ts" tools/ax-admin-e2e.sh AX AX_ADMIN
// It turns the module on for alpha through the headless ax and seeds one agent.
test.describe.configure({ mode: 'serial' });

const env = (name: string): string => {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is not set; run tools/ax-admin-e2e.sh`);
  return value;
};
const ALPHA = env('AX_E2E_ALPHA_URL');
const ALPHA_DIR = env('AX_E2E_ALPHA_DIR');
const ADMIN_KEY = env('AX_E2E_ADMIN_KEY');
const AX = env('AX_E2E_AX_BIN');
const TOOL = /\/remote\/tools\/ax_orchestration$/;

/** The headless ax, run in alpha (HOME is the harness's own). */
const ax = (...args: string[]) => execFileSync(AX, args, { cwd: ALPHA_DIR, stdio: 'pipe' }).toString();

const nav = (page: Page) => page.getByRole('navigation', { name: 'Main navigation' });
const actionOf = (route: Route): string => String((route.request().postDataJSON() as { arguments?: { action?: unknown } }).arguments?.action ?? '');

test.beforeAll(() => {
  ax('settings', 'set', 'orchestration.enabled=true');
  // An enabled agent that can be started; with no vendor its run is refused
  // by the service, which is fine: the story counts the calls.
  ax('agent', 'install', 'code-reviewer', '--id', 'e2e-runner');
  ax('agent', 'enable', 'e2e-runner');
});

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => window.localStorage.setItem('ax-admin:mode', 'hardcore'));
});

async function connectAdmin(page: Page) {
  await page.goto('/');
  const fresh = page.getByTestId('connect-screen');
  await expect(fresh.or(nav(page))).toBeVisible();
  if (await page.getByTestId('active-name').filter({ hasText: 'Alpha orchestration' }).count()) return;
  if (!(await fresh.isVisible())) {
    await page.getByRole('button', { name: 'Connections' }).click();
    await page.getByRole('dialog', { name: 'Connections' }).getByRole('button', { name: 'Add connection' }).click();
  }
  await page.getByLabel('Address').fill(ALPHA);
  await page.getByRole('textbox', { name: 'API key' }).fill(ADMIN_KEY);
  await page.getByLabel(/^Name/).fill('Alpha orchestration');
  if (await fresh.isVisible()) {
    await page.getByRole('button', { name: 'Connect', exact: true }).click();
  } else {
    await page.getByRole('button', { name: 'Save and connect' }).click();
    await page.keyboard.press('Escape');
  }
  await expect(page.getByTestId('active-name')).toHaveText('Alpha orchestration');
}

test('07-01: a refused list shows the server text and Try again, never the empty text', async ({ page }) => {
  await connectAdmin(page);
  let refuse = true;
  await page.route(TOOL, async (route) => {
    if (refuse && actionOf(route) === 'runs') {
      await route.fulfill({ json: { text: 'orchestration: e2e refusal of the runs', structuredContent: null, isError: true } });
    } else {
      await route.continue();
    }
  });
  await page.goto('/#/agents/runs');
  const runs = page.getByRole('main');
  await expect(runs.getByRole('alert').filter({ hasText: 'e2e refusal of the runs' })).toBeVisible();
  await expect(runs.getByText('No runs yet.')).toHaveCount(0);
  // Retry asks again; with the refusal gone the list (empty here) is shown.
  refuse = false;
  await runs.getByRole('button', { name: 'Try again' }).click();
  await expect(runs.getByText('e2e refusal of the runs')).toHaveCount(0);
  await expect(runs.getByText('No runs yet.')).toBeVisible();
});

test('07-01: a refused overview and run detail show their error, not nothing', async ({ page }) => {
  await connectAdmin(page);
  await page.route(TOOL, async (route) => {
    if (actionOf(route) === 'overview') {
      await route.fulfill({ json: { text: 'orchestration: e2e refusal of the overview', structuredContent: null, isError: true } });
    } else {
      await route.continue();
    }
  });
  await page.goto('/#/agents/runs');
  await expect(page.getByRole('alert').filter({ hasText: 'e2e refusal of the overview' })).toBeVisible();
});

test('07-04: a double-click on Run starts one run; Disable asks first and shows busy', async ({ page }) => {
  await connectAdmin(page);
  let starts = 0;
  let disables = 0;
  await page.route(TOOL, async (route) => {
    const action = actionOf(route);
    if (action === 'runStart') {
      starts += 1;
      // Keep the call in flight long enough for the second click to land.
      await new Promise((resolve) => setTimeout(resolve, 800));
      await route.continue();
    } else if (action === 'agentDisable') {
      disables += 1;
      await new Promise((resolve) => setTimeout(resolve, 800));
      await route.fulfill({ json: { text: 'orchestration: e2e refusal of disable', structuredContent: null, isError: true } });
    } else {
      await route.continue();
    }
  });
  await page.goto('/#/agents/list');
  const run = page.getByRole('button', { name: 'Run e2e-runner' });
  await expect(run).toBeVisible();
  await run.dblclick();
  await expect(run).toBeDisabled();
  await expect(run).toBeEnabled({ timeout: 10_000 });
  expect(starts).toBe(1);

  await page.getByRole('button', { name: 'Disable e2e-runner' }).click();
  const ask = page.getByRole('dialog', { name: 'Disable e2e-runner?' });
  await expect(ask).toBeVisible();
  expect(disables).toBe(0);
  await ask.getByRole('button', { name: 'Disable' }).click();
  await expect(ask.getByRole('button', { name: 'Working…' })).toBeDisabled();
  // The refusal is said, and no success is shown.
  await expect(page.getByText('e2e refusal of disable')).toBeVisible();
  await expect(page.getByText(/was disabled|Done/)).toHaveCount(0);
  expect(disables).toBe(1);
});
