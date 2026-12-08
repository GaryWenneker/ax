import { existsSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';

// Learned memory in ax-admin (AX-SPEC-INTELLIGENCE-001 P13.A–P13.D, P13.G; docs/specs/ax-admin/SPEC.md).
// Run on its own: AX_E2E_PLAYWRIGHT_ARGS="e2e/learnedMemory.spec.ts" tools/ax-admin-e2e.sh AX AX_ADMIN
// Written in P13-R09 and not run there (OD-35): the first run is the owner's.
// The machine config is shared with the other specs, so it is put back afterwards.
test.describe.configure({ mode: 'serial' });

const env = (name: string): string => {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is not set; run tools/ax-admin-e2e.sh`);
  return value;
};
const ALPHA = env('AX_E2E_ALPHA_URL');
const ALPHA_DIR = env('AX_E2E_ALPHA_DIR');
const ADMIN_KEY = env('AX_E2E_ADMIN_KEY');
const AX_BIN = env('AX_E2E_AX_BIN');
const LEARNED_PAGES = ['Knowledge', 'Conflicts', 'Datasets', 'Training', 'Evaluations'];

const nav = (page: Page) => page.getByRole('navigation', { name: 'Main navigation' });
const machineConfig = () => join(homedir(), '.ax', 'config.json');
/** The machine config before this spec, or null when there was none. */
let savedConfig: string | null = null;

/** `ax` in alpha's folder, with the sandbox home, answering JSON. */
const ax = (args: string[]): unknown => JSON.parse(execFileSync(AX_BIN, args, { cwd: ALPHA_DIR }).toString());

test.beforeAll(() => {
  savedConfig = existsSync(machineConfig()) ? readFileSync(machineConfig(), 'utf8') : null;
});

test.afterAll(() => {
  if (savedConfig === null) rmSync(machineConfig(), { force: true });
  else writeFileSync(machineConfig(), savedConfig);
});

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => window.localStorage.setItem('ax-admin:mode', 'hardcore'));
});

/** Connects alpha with the admin key, on an empty ax-admin or next to saved connections. */
async function connectAdmin(page: Page) {
  await page.goto('/');
  const fresh = page.getByTestId('connect-screen');
  await expect(fresh.or(nav(page))).toBeVisible();
  if (!(await fresh.isVisible())) {
    await page.getByRole('button', { name: 'Connections' }).click();
    await page.getByRole('dialog', { name: 'Connections' }).getByRole('button', { name: 'Add connection' }).click();
  }
  await page.getByLabel('Address').fill(ALPHA);
  await page.getByRole('textbox', { name: 'API key' }).fill(ADMIN_KEY);
  await page.getByLabel(/^Name/).fill('Alpha learned');
  if (await fresh.isVisible()) {
    await page.getByRole('button', { name: 'Connect', exact: true }).click();
  } else {
    await page.getByRole('button', { name: 'Save and connect' }).click();
    await page.keyboard.press('Escape');
  }
  await expect(page.getByTestId('active-name')).toHaveText('Alpha learned');
}

test('off: only the Overview of learned memory is offered, and it says why', async ({ page }) => {
  await connectAdmin(page);
  await expect(nav(page).getByRole('link', { name: 'Overview', exact: true }).first()).toBeVisible();
  for (const name of LEARNED_PAGES) {
    // Evaluations of Neural Intelligence may share the label: count the learned route only.
    await expect(nav(page).locator(`a[href$="#/learned/${name.toLowerCase()}"]`)).toHaveCount(0);
  }
  await page.goto('/#/learned/overview');
  await expect(page.getByRole('region', { name: 'Learned memory', exact: true })).toBeVisible();
  await page.goto('/#/system/settings');
  await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Learned memory' }).click();
  await expect(page.getByTestId('module-learned-memory')).toContainText('Learned memory is off');
});

const openLearnedSettings = async (page: Page) => {
  await page.goto('/#/system/settings');
  await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Learned memory' }).click();
};

// OD-36 (P13-C02): the machine-wide switches are read-only in AX Admin; they
// are switched on with `ax settings set` on the server.
test('switched on with ax settings set on the server, the pages appear', async ({ page }) => {
  await openLearnedSettings(page);
  for (const [key, name] of [
    ['memoryProviders.enabled', 'Memory provider layer'],
    ['memoryProviders.providers.learned', 'Learned memory'],
    ['learnedMemory.training.enabled', 'Training'],
  ] as const) {
    const row = page.locator(`[data-setting="${key}"]`);
    await expect(row).toContainText('whole machine');
    await expect(row).toContainText('read-only');
    await expect(row).toContainText('Machine-wide; change it with `ax settings set` on the server.');
    await expect(row.getByRole('switch', { name })).toBeDisabled();
  }
  await expect(page.getByTestId('module-learned-memory')).toContainText('ax settings set');

  ax(['settings', 'set', 'memoryProviders.enabled=true', 'memoryProviders.providers.learned=true', '--json']);
  const saved = JSON.parse(readFileSync(machineConfig(), 'utf8'));
  expect(saved.memoryProviders.enabled).toBe(true);
  expect(saved.memoryProviders.providers.learned).toBe(true);

  await page.reload();
  await openLearnedSettings(page);
  await expect(page.getByTestId('module-learned-memory')).toContainText('Learned memory is on');
  await expect(page.locator('[data-setting="memoryProviders.providers.learned"]').getByRole('switch', { name: 'Learned memory' })).toBeDisabled();
  for (const name of LEARNED_PAGES) {
    await expect(nav(page).locator(`a[href$="#/learned/${name.toLowerCase()}"]`)).toHaveCount(1);
  }
});

test('the project restriction is changed from AX Admin', async ({ page }) => {
  await openLearnedSettings(page);
  const row = page.locator('[data-setting="learnedMemory.training.project.enabled"]');
  const allow = row.getByRole('switch', { name: 'Allow training in this project' });
  await expect(allow).toBeEnabled();
  const bar = page.getByRole('region', { name: 'Unsaved changes' });
  // Off for this project, then back on: the machine file is not touched.
  const machineBefore = readFileSync(machineConfig(), 'utf8');
  for (let round = 0; round < 2; round += 1) {
    await allow.click();
    await expect(bar).toContainText('1 unsaved change');
    await bar.getByRole('button', { name: 'Save changes' }).click();
    await expect(bar).toHaveCount(0);
  }
  await expect(allow).toHaveAttribute('aria-checked', 'true');
  expect(readFileSync(machineConfig(), 'utf8')).toBe(machineBefore);
});

test('a derived record opens with its lineage and is marked advisory', async ({ page }) => {
  ax(['tool', 'ax_remember', '--args', JSON.stringify({ kind: 'decision', title: 'Billing currency', body: 'Invoices are issued monthly in euros.' }), '--json']);
  ax(['learned-memory', 'consolidate', '--json']);
  await page.goto('/#/learned/knowledge');
  const open = page.getByRole('button', { name: /^Open record / }).first();
  await expect(open).toBeVisible();
  const label = (await open.getAttribute('aria-label')) ?? '';
  const id = label.replace('Open record ', '');
  await open.click();
  await expect(page.getByText(`Record ${id}`).first()).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Lineage', level: 3 })).toBeVisible();
  await expect(page.getByRole('region', { name: `Lineage of ${id}` })).toBeVisible();
  await expect(page.getByText('Derived (advisory)').first()).toBeVisible();
  // Never styled or worded as verified evidence.
  await expect(page.getByText(/verified/i)).toHaveCount(0);
});

test('the Overview lists the deferred parts from discovery', async ({ page }) => {
  await page.goto('/#/learned/overview');
  const components = page.getByRole('table', { name: 'Components and their state' });
  await expect(components).toBeVisible();
  await expect(components.getByRole('rowgroup', { name: 'Deferred parts' }).getByRole('row')).toHaveCount(5);
});

test('the Admin log shows the project change as a done settings set, with keys and no values', async ({ page }) => {
  await page.goto('/#/activity/admin-log');
  const table = page.getByRole('table', { name: 'Admin log' });
  await expect(table).toBeVisible();
  for (const column of ['At', 'Action', 'Subject', 'Who', 'Outcome']) {
    await expect(table.getByRole('columnheader', { name: column })).toBeVisible();
  }
  const row = table.getByRole('row').filter({ hasText: 'Settings' }).filter({ hasText: 'set' }).first();
  await expect(row).toContainText('done');
  await expect(table).not.toContainText('true');
});

// The Governance page is shown only when alpha's ax.json sets
// governance.stateFile, which the shared harness project does not; its
// answers are covered by crates/ax-mcp/tests/p13_governance.rs.

test('Training: plan is a dry run, start and cancel need a trainer', async ({ page }) => {
  await page.goto('/#/learned/training');
  await expect(page.getByRole('button', { name: 'Plan a job (dry run)' })).toBeVisible();
});

// Cancelling a running job needs a stand-in trainer process configured in the
// machine file (learnedMemory.training.trainer.command), which
// tools/ax-admin-e2e.sh does not provide yet.
test.fixme('a running training job is cancelled from its row', async ({ page }) => {
  await page.goto('/#/learned/training');
  await page.getByRole('button', { name: 'Start training' }).click();
  const cancel = page.getByRole('button', { name: /^Cancel job / }).first();
  await cancel.click();
  await expect(page.getByText('cancelled').first()).toBeVisible();
});
