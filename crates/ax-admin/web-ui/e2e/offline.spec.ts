import { randomUUID } from 'node:crypto';
import { mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';

// Offline & recovery (docs/specs/resilient-memory, Phase G).
// Run on its own: AX_E2E_PLAYWRIGHT_ARGS="e2e/offline.spec.ts" tools/ax-admin-e2e.sh AX AX_ADMIN
// Events are written into alpha's spool the way an agent without ax writes them:
// a JSON file renamed into .ax/offline/pending/.
test.describe.configure({ mode: 'serial' });

const env = (name: string): string => {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is not set; run tools/ax-admin-e2e.sh`);
  return value;
};
const ALPHA = env('AX_E2E_ALPHA_URL');
const ALPHA_DIR = env('AX_E2E_ALPHA_DIR');
const ADMIN_KEY = env('AX_E2E_ADMIN_KEY');
const SPOOL = join(ALPHA_DIR, '.ax', 'offline');
const HEADING = 'Offline & recovery';

const nav = (page: Page) => page.getByRole('navigation', { name: 'Main navigation' });
const card = (page: Page, name: string) => page.getByRole('region', { name, exact: true });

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
  await page.getByLabel(/^Name/).fill('Alpha offline');
  if (await fresh.isVisible()) {
    await page.getByRole('button', { name: 'Connect', exact: true }).click();
  } else {
    await page.getByRole('button', { name: 'Save and connect' }).click();
    // Back in the list once saved; only then does Escape close the dialog.
    const dialog = page.getByRole('dialog', { name: 'Connections' });
    await expect(dialog.getByRole('option', { selected: true })).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(dialog).toBeHidden();
  }
  await expect(page.getByTestId('active-name')).toHaveText('Alpha offline');
}

/** An event file, published atomically: written beside pending/ and renamed in. */
function publish(project: string, type: string, payload: object, extra: object = {}): string {
  const id = randomUUID();
  const event = {
    protocol: 'ax.offline', schema_version: 1, event_id: id, event_type: type, publication: 'atomic',
    created_at: new Date().toISOString().replace(/\.\d+Z$/, 'Z'), project_id: project,
    stream_id: 'offline:e2e', sequence: 0, source: { agent: 'e2e-agent', transport: 'offline' }, payload, ...extra,
  };
  const staging = join(SPOOL, 'staging');
  mkdirSync(staging, { recursive: true });
  const tmp = join(staging, `${id}.tmp`);
  writeFileSync(tmp, JSON.stringify(event, null, 2));
  renameSync(tmp, join(SPOOL, 'pending', `${id}.json`));
  return id;
}

test('G.8: the page is in the System group and says when there is no spool', async ({ page }) => {
  await connectAdmin(page);
  await nav(page).getByRole('link', { name: HEADING }).click();
  await expect(page.getByRole('heading', { name: HEADING, level: 1 })).toBeVisible();
  await expect(page).toHaveURL(/#\/system\/offline$/);
  const state = card(page, 'State');
  await expect(state).toContainText(/no spool|healthy/);
  // A client that never uploaded is unknown, never zero.
  await expect(card(page, 'Clients')).toContainText('its state is UNKNOWN, not empty');
});

test('G.8: synced events, a conflict and its decision', async ({ page }) => {
  await page.goto('/#/system/offline');
  await expect(page.getByRole('heading', { name: HEADING, level: 1 })).toBeVisible();
  // Sync now creates the spool when there is none; it then knows its project.
  await card(page, 'Recovery').getByRole('button', { name: 'Sync now' }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Import now' }).click();
  await expect(card(page, 'Recovery').getByRole('status')).toBeVisible();
  const project = JSON.parse(readFileSync(join(SPOOL, 'manifest.json'), 'utf8')).project_id as string;
  expect(project).toBeTruthy();

  publish(project, 'decision.recorded', { title: 'Offline decision', body: 'Written while ax was away' },
    { session_id: 'sess-e2e', references: { plan_id: 'plan-e2e', step_id: 'G.8' } });
  const deletion = publish(project, 'memory.deleted', { memory_id: 'no-such-memory' });

  await card(page, 'Recovery').getByRole('button', { name: 'Validate' }).click();
  await expect(card(page, 'Recovery').getByRole('status')).toContainText('2 checked, all valid. Nothing was moved.');
  await card(page, 'Recovery').getByRole('button', { name: 'Sync now' }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Import now' }).click();
  await expect(card(page, 'Recovery').getByRole('status')).toContainText('1 imported');
  await page.getByRole('button', { name: 'Refresh' }).click();
  await expect(card(page, 'Imports')).toContainText('done');

  // The delete waits for a person; the browser only shows how to apply it.
  const events = card(page, 'Events');
  await events.getByRole('tab', { name: /conflicts/ }).click();
  await events.getByRole('row', { name: /memory\.deleted/ }).click();
  const detail = page.getByLabel(`Event ${deletion}`);
  await expect(detail).toContainText('authorizes exactly this event');
  await expect(detail).toContainText(`ax offline resolve ${deletion} --apply --yes`);
  await detail.getByLabel('Note for the audit trail').fill('e2e: the memory never existed');
  await detail.getByRole('button', { name: 'Dismiss' }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Dismiss' }).click();
  await expect(card(page, 'Decisions')).toContainText('e2e: the memory never existed');

  // Filters narrow the synced folder to the session.
  await events.getByRole('tab', { name: /synced/ }).click();
  await events.getByLabel('Session', { exact: true }).fill('sess-e2e');
  await expect(events.getByRole('status')).toContainText('1 of');
  await events.getByLabel('Session', { exact: true }).fill('nobody');
  await expect(events).toContainText('No event matches');
});

test('G.8: a settings change is checked, saved in ax.json and shown', async ({ page }) => {
  await page.goto('/#/system/offline');
  const settings = card(page, 'Settings');
  await settings.getByLabel('Retention (days)').fill('99999');
  await expect(settings).toContainText('0 to 3,650');
  await expect(settings.getByRole('button', { name: 'Save' })).toBeDisabled();
  // 30 is the default, so a real change uses another value.
  await settings.getByLabel('Retention (days)').fill('45');
  await settings.getByRole('button', { name: 'Save' }).click();
  await expect.poll(() => JSON.parse(readFileSync(join(ALPHA_DIR, 'ax.json'), 'utf8')).offline?.retention_days).toBe(45);
  await expect(settings.getByLabel('Retention (days)')).toHaveValue('45');
});

test('G.8: exported diagnostics hold no payloads', async ({ page }) => {
  await page.goto('/#/system/offline');
  const download = page.waitForEvent('download');
  await card(page, 'Recovery').getByRole('button', { name: 'Export diagnostics' }).click();
  const file = await download;
  const text = readFileSync(await file.path(), 'utf8');
  expect(JSON.parse(text).kind).toBe('ax.offline.diagnostics');
  expect(text).not.toContain('Written while ax was away');
});
