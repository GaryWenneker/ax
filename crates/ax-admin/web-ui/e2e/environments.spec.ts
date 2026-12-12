import { spawn } from 'node:child_process';
import { expect, test, type Page } from '@playwright/test';

// Environments: an ax in a temporary folder on a free port is added, started,
// restarted and stopped through the page, and its commands are written for
// this computer. Needs an ax-admin with no saved connections whose ax home
// (AX_HOME_DIR) is a temporary folder, and:
//   AX_ADMIN_URL         the ax-admin under test
//   AX_E2E_ENV_FOLDER    an indexed folder with .ax/remote-mcp.json (ax mcp remote init)
//   AX_E2E_ENV_PORT      a free port for its ax
//   AX_E2E_SCREENSHOTS   optional: where the documentation screenshots go
//   AX_E2E_AX            optional: the ax program, to start one by hand that AX Admin did not start
test.describe.configure({ mode: 'serial' });

const need = (name: string): string => {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is not set`);
  return value;
};
const FOLDER = need('AX_E2E_ENV_FOLDER');
const PORT = need('AX_E2E_ENV_PORT');
const NAME = 'e2e-scratch';

async function shot(page: Page, name: string) {
  const dir = process.env.AX_E2E_SCREENSHOTS;
  if (!dir) return;
  await page.waitForTimeout(700); // let the blade or drawer finish sliding in
  await page.screenshot({ path: `${dir}/${name}.png`, fullPage: false });
}

const card = (page: Page) => page.getByTestId('environments');
const row = (page: Page) => card(page).locator('tr, li.env-row').filter({ hasText: NAME });

async function health(): Promise<number | null> {
  try {
    return (await fetch(`http://127.0.0.1:${PORT}/health`)).status;
  } catch {
    return null;
  }
}

test('an environment is added in a blade, with a free port suggested', async ({ page }) => {
  await page.goto('/');
  await expect(page.getByTestId('connect-screen')).toBeVisible();
  await expect(card(page)).toBeVisible();
  await page.getByTestId('env-add').click();
  const blade = page.getByTestId('env-blade');
  await expect(blade).toBeVisible();
  const folder = blade.getByLabel('Folder', { exact: true });
  await expect(folder).toBeFocused();
  await expect(blade.getByLabel('Port', { exact: true })).not.toHaveValue('');
  await folder.fill(FOLDER);
  await blade.getByLabel('Port', { exact: true }).fill(PORT);
  await blade.getByLabel(/^Name/).fill(NAME);
  await shot(page, 'environments-add');
  await page.getByTestId('env-save').click();
  await expect(blade).toHaveCount(0);
  await expect(row(page)).toContainText('Stopped');
  await expect(row(page)).toContainText(PORT);
});

test('it starts from the page and shows pid, version, uptime and health', async ({ page }) => {
  await page.goto('/');
  await row(page).getByRole('button', { name: `Start ${NAME}` }).click();
  await expect(row(page)).toContainText('Running', { timeout: 70_000 });
  await expect(row(page)).toContainText('200');
  await expect(row(page)).toContainText('Started here');
  await expect(row(page)).toContainText(/ax \d{4}\.\d+/);
  expect(await health()).toBe(200);
  await card(page).scrollIntoViewIfNeeded();
  await shot(page, 'environments');
});

test('its drawer gives the commands for this computer, each with cd into the folder', async ({ page }) => {
  await page.goto('/');
  await row(page).getByRole('button', { name: `Open ${NAME}` }).click();
  const detail = page.getByTestId('env-detail');
  await expect(detail).toBeVisible();
  const windows = process.platform === 'win32';
  const cd = windows ? `cd "${FOLDER}"` : `cd "${FOLDER}"`;
  await expect(detail).toContainText(cd);
  await expect(detail).toContainText(`${windows ? 'ax.exe' : 'ax'} mcp remote serve --config ${windows ? '.ax\\remote-mcp.json' : '.ax/remote-mcp.json'} --port ${PORT}`);
  await expect(detail).toContainText('This computer');
  await shot(page, 'environments-detail');
  await page.keyboard.press('Escape');
});

test('the quick start names the folder and starts with cd there', async ({ page }) => {
  await page.goto('/');
  const where = page.getByTestId('quick-start-where');
  await expect(where).toContainText(`on port ${PORT}`);
  await expect(where).toContainText('On this computer');
  await expect(page.getByTestId('quick-start')).toContainText(`cd "${FOLDER}"`);
  await page.getByTestId('quick-start').scrollIntoViewIfNeeded();
  await shot(page, 'environments-quick-start');
});

const pidOf = async (page: Page) => (await row(page).innerText()).match(/PID\s+(\d+)/)?.[1] ?? null;

test('it restarts as a new process', async ({ page }) => {
  await page.goto('/');
  const before = await pidOf(page);
  expect(before).not.toBeNull();
  await row(page).getByRole('button', { name: `Restart ${NAME}` }).click();
  await expect(page.getByRole('status').filter({ hasText: `${NAME} restarted.` })).toBeVisible({ timeout: 100_000 });
  await expect(row(page)).toContainText('Running');
  await expect.poll(() => pidOf(page), { timeout: 15_000 }).not.toBe(before);
});

test('AX Admin switches to it, and stops it from the Environments page', async ({ page }) => {
  const key = process.env.AX_E2E_ENV_KEY;
  test.skip(!key, 'AX_E2E_ENV_KEY (the key ax mcp remote init printed) is not set');
  await page.goto('/');
  await row(page).getByRole('button', { name: `Use ${NAME} in AX Admin` }).click();
  const blade = page.getByTestId('env-connect');
  await expect(blade.getByRole('textbox', { name: 'Address' })).toHaveValue(new RegExp(`127\\.0\\.0\\.1:${PORT}/projects/`));
  await blade.getByRole('textbox', { name: 'API key' }).fill(key ?? '');
  await blade.getByRole('button', { name: 'Connect', exact: true }).click();
  await expect(page.getByRole('navigation', { name: 'Main navigation' })).toBeVisible({ timeout: 30_000 });
  await page.goto('/#/system/environments');
  await expect(row(page)).toContainText('In use');
  await expect(row(page)).toContainText('Started here');
  await shot(page, 'environments-page');
  await row(page).getByRole('button', { name: `Stop ${NAME}` }).click();
  await expect(row(page)).toContainText('Stopped', { timeout: 40_000 });
  expect(await health()).toBe(null);
  await page.getByRole('button', { name: 'Disconnect' }).click();
  await expect(page.getByTestId('connect-screen')).toBeVisible();
});

test('it stops, and is removed from the list without touching the folder', async ({ page }) => {
  await page.goto('/');
  if ((await health()) !== null) {
    await row(page).getByRole('button', { name: `Stop ${NAME}` }).click();
    await expect(row(page)).toContainText('Stopped', { timeout: 40_000 });
  }
  expect(await health()).toBe(null);
  await row(page).getByRole('button', { name: `Remove ${NAME} from the list` }).click();
  await page.getByRole('button', { name: 'Remove', exact: true }).click();
  await expect(row(page)).toHaveCount(0);
});

test('an ax AX Admin did not start is only stopped after a confirmation', async ({ page }) => {
  const program = process.env.AX_E2E_AX;
  test.skip(!program, 'AX_E2E_AX is not set');
  const child = spawn(program ?? 'ax', ['mcp', 'remote', 'serve', '--config', '.ax/remote-mcp.json', '--port', PORT], { cwd: FOLDER, detached: true, stdio: 'ignore' });
  child.unref();
  await expect.poll(health, { timeout: 60_000 }).toBe(200);
  await page.goto('/');
  await page.getByTestId('env-add').click();
  const blade = page.getByTestId('env-blade');
  await blade.getByLabel('Folder', { exact: true }).fill(FOLDER);
  await blade.getByLabel('Port', { exact: true }).fill(PORT);
  await blade.getByLabel(/^Name/).fill(NAME);
  await page.getByTestId('env-save').click();
  await expect(row(page)).toContainText('Running');
  await expect(row(page)).not.toContainText('Started here');
  await row(page).getByRole('button', { name: `Stop ${NAME}` }).click();
  const dialog = page.getByRole('dialog', { name: /did not start/ });
  await expect(dialog).toContainText(`pid ${child.pid}`);
  await shot(page, 'environments-confirm');
  await dialog.getByRole('button', { name: 'Cancel' }).click();
  expect(await health()).toBe(200);
  await row(page).getByRole('button', { name: `Stop ${NAME}` }).click();
  await page.getByRole('dialog', { name: /did not start/ }).getByRole('button', { name: 'Stop it' }).click();
  await expect(row(page)).toContainText('Stopped', { timeout: 40_000 });
  expect(await health()).toBe(null);
  await row(page).getByRole('button', { name: `Remove ${NAME} from the list` }).click();
  await page.getByRole('button', { name: 'Remove', exact: true }).click();
  await expect(row(page)).toHaveCount(0);
});
