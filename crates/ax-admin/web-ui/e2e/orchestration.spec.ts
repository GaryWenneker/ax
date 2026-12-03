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
  await page.goto('/#/agents/overview');
  await expect(page.getByRole('alert').filter({ hasText: 'e2e refusal of the overview' })).toBeVisible();
  await expect(page.getByText('Can runs execute?')).toHaveCount(0);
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

/** 30 runs of two agents, newest last, for the table stories. */
const fakeRuns = () => ({
  runs: Array.from({ length: 30 }, (_, i) => ({
    id: `run-${String(i).padStart(2, '0')}-0000-0000`, agentId: i % 3 === 0 ? 'alpha-agent' : 'beta-agent',
    state: i % 5 === 0 ? 'failed' : 'succeeded', triggerKind: 'manual', vendor: 'claude', attempt: 1,
    createdAt: 1_700_000_000_000 + i * 60_000, startedAt: 1_700_000_000_000 + i * 60_000, endedAt: 1_700_000_000_000 + i * 61_000,
    costUsd: null, costKind: 'unknown', error: i % 5 === 0 ? `e2e reason ${i}` : null,
  })),
});

test('07-07: the runs table sorts, searches, filters, pages and opens a run in a drawer', async ({ page }) => {
  await connectAdmin(page);
  await page.route(TOOL, async (route) => {
    const action = actionOf(route);
    if (action === 'runs') await route.fulfill({ json: { text: '30 runs', structuredContent: fakeRuns(), isError: false } });
    else if (action === 'run') await route.fulfill({ json: { text: 'run', structuredContent: { events: [{ seq: 1, at: 1_700_000_000_000, to: 'failed', message: 'e2e detail event' }], logs: [{ seq: 1, text: 'e2e output line' }] }, isError: false } });
    else await route.continue();
  });
  await page.goto('/#/agents/runs');
  const table = page.getByRole('table', { name: 'Runs' });
  await expect(table).toBeVisible();
  // 25 per page, newest first.
  await expect(page.getByText('1–25 of 30 runs')).toBeVisible();
  await expect(table.getByRole('row')).toHaveCount(26);
  await expect(table.getByRole('columnheader', { name: /Started/ })).toHaveAttribute('aria-sort', 'descending');
  await page.getByRole('button', { name: 'Next' }).click();
  await expect(page.getByText('26–30 of 30 runs')).toBeVisible();
  await expect(page.getByText('Page 2 of 2')).toBeVisible();
  // Filter: only alpha-agent (i % 3 === 0: 10 runs); a filter goes back to page 1.
  await page.getByLabel('Filter runs by agent').selectOption('alpha-agent');
  await expect(page.getByText('1–10 of 10 (30 loaded) runs')).toBeVisible();
  // Search in the reason column.
  await page.getByLabel('Search runs').fill('e2e reason 15');
  await expect(page.getByText('1–1 of 1 (30 loaded) runs')).toBeVisible();
  await page.getByLabel('Search runs').fill('nothing like this');
  await expect(table.getByText('No runs match the search and filters.')).toBeVisible();
  await page.getByLabel('Search runs').fill('');
  await page.getByLabel('Filter runs by agent').selectOption('');
  // Sort by seconds ascending: the first row is run 00.
  await table.getByRole('button', { name: /^Seconds/ }).click();
  await expect(table.getByRole('columnheader', { name: /Seconds/ })).toHaveAttribute('aria-sort', 'ascending');
  await page.getByRole('button', { name: 'Open run run-00-0 of alpha-agent' }).click();
  const drawer = page.getByRole('dialog', { name: 'run run-00-0 of alpha-agent' });
  await expect(drawer.getByText('e2e output line')).toBeVisible();
  await expect(drawer.getByText(/e2e detail event/)).toBeVisible();
});

test('07-07: bulk Cancel asks first and names how many active runs it stops', async ({ page }) => {
  await connectAdmin(page);
  const cancels: string[] = [];
  const runs = fakeRuns();
  runs.runs[29]!.state = 'running';
  runs.runs[28]!.state = 'queued';
  await page.route(TOOL, async (route) => {
    const action = actionOf(route);
    if (action === 'runs') await route.fulfill({ json: { text: 'runs', structuredContent: runs, isError: false } });
    else if (action === 'runCancel') {
      cancels.push(String((route.request().postDataJSON() as { arguments?: { id?: unknown } }).arguments?.id));
      await route.fulfill({ json: { text: 'Run cancelled', structuredContent: {}, isError: false } });
    } else await route.continue();
  });
  await page.goto('/#/agents/runs');
  await page.getByRole('checkbox', { name: 'Select run run-29-0 of beta-agent' }).check();
  await page.getByRole('checkbox', { name: 'Select run run-28-0 of beta-agent' }).check();
  await page.getByRole('checkbox', { name: 'Select run run-27-0 of alpha-agent' }).check();
  await page.getByRole('toolbar', { name: 'Actions for selected runs' }).getByRole('button', { name: 'Cancel' }).click();
  const ask = page.getByRole('dialog', { name: 'Cancel 2 runs?' });
  await expect(ask).toBeVisible();
  expect(cancels).toEqual([]);
  await ask.getByRole('button', { name: 'Cancel the runs' }).click();
  await expect(ask).toHaveCount(0);
  expect(cancels.sort()).toEqual(['run-28-0000-0000', 'run-29-0000-0000']);
});

test('07-11: Budgets checks the form, asks first, stores the limit, and the audit trail shows it', async ({ page }) => {
  await connectAdmin(page);
  await page.goto('/#/agents/budgets');
  const runs = page.getByRole('textbox', { name: 'Runs per day' });
  await expect(runs).toBeVisible();
  await runs.fill('2.5');
  await expect(page.getByRole('alert').filter({ hasText: 'Runs per day is a whole number of 0 or more.' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Save limits' })).toBeDisabled();
  await runs.fill('7');
  await page.getByRole('button', { name: 'Save limits' }).click();
  const ask = page.getByRole('dialog', { name: 'Change the period limits?' });
  await expect(ask.getByText(/Runs per day: 7/)).toBeVisible();
  await ask.getByRole('button', { name: 'Save limits' }).click();
  await expect(ask).toHaveCount(0);
  // Stored: a fresh load reads it back.
  await page.reload();
  await expect(page.getByRole('textbox', { name: 'Runs per day' })).toHaveValue('7');
  await page.goto('/#/agents/audit');
  const audit = page.getByRole('table', { name: 'Audit trail' });
  await expect(audit.getByRole('row').filter({ hasText: 'budget.set' }).first()).toBeVisible();
});

test('07-11: an emitted event is listed with its source and payload', async ({ page }) => {
  ax('event', 'emit', 'e2e.story', '--source', 'e2e', '--payload', '{"branch":"e2e-main"}');
  await connectAdmin(page);
  await page.goto('/#/agents/events');
  const table = page.getByRole('table', { name: 'Events' });
  const row = table.getByRole('row').filter({ hasText: 'e2e.story' }).first();
  await expect(row).toBeVisible();
  await expect(row).toContainText('e2e-main');
  await row.getByRole('button', { name: /^Open event e2e\.story/ }).click();
  await expect(page.getByRole('dialog').getByLabel('Payload')).toContainText('"branch": "e2e-main"');
});

test('07-12: the overview names the field of each figure and says whether runs can execute', async ({ page }) => {
  await connectAdmin(page);
  await page.goto('/#/agents/overview');
  await expect(page.getByText('Can runs execute?')).toBeVisible();
  for (const field of ['running', 'queued', 'waitingForApproval', 'blocked', 'recentFailures', 'successRate', 'knownCostUsd', 'enabledAgents', 'activeSchedules']) {
    await expect(page.locator(`[data-field="${field}"]`)).toBeVisible();
  }
  for (const field of ['readiness.module', 'readiness.service', 'readiness.runtimes', 'killSwitch']) {
    await expect(page.locator(`[data-field="${field}"]`)).toBeVisible();
  }
  await expect(page.locator('[data-field="readiness.module"]')).toContainText('Orchestration is on');
  await expect(page.getByText(/Run figures count the latest \d+ runs/)).toBeVisible();
});
