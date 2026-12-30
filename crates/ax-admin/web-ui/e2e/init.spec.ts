import { existsSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { expect, test, type APIRequestContext, type Page } from '@playwright/test';

// Initialize and start ax from AX Admin. Run with tools/ax-admin-init-e2e.sh AX AX_ADMIN:
// it gives a throwaway HOME, an empty ax-admin and scratch folders on isolated ports.
test.describe.configure({ mode: 'serial' });

const FOLDER = process.env.AX_E2E_INIT_FOLDER ?? '';
const BARE = process.env.AX_E2E_INIT_BARE ?? '';
const PORT = Number(process.env.AX_E2E_INIT_PORT ?? '0');
test.skip(!FOLDER || !BARE || !PORT, 'run through tools/ax-admin-init-e2e.sh');

const shot = async (page: Page, name: string) => {
  const dir = process.env.AX_E2E_SCREENSHOTS;
  if (!dir) return;
  await page.waitForTimeout(700);
  await page.screenshot({ path: `${dir}/${name}.png` });
};

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => window.localStorage.setItem('ax-admin:mode', 'pro'));
});

/** Choose `folder` in the folder picker: Go to a path, then Choose this folder. */
async function chooseFolder(page: Page, folder: string) {
  await page.getByTestId('init-folder').click();
  const picker = page.getByTestId('folder-picker');
  await expect(picker).toBeVisible();
  await picker.getByRole('button', { name: 'Go to a path' }).click();
  await picker.getByTestId('folder-picker-path').fill(folder);
  await picker.getByTestId('folder-picker-path').press('Enter');
  await expect(picker.locator('.fp-current')).toHaveAttribute('title', folder);
  await picker.getByTestId('folder-picker-choose').click();
  await expect(picker).toHaveCount(0);
  await expect(page.getByTestId('init-folder')).toHaveAttribute('data-folder', folder);
}

async function api(request: APIRequestContext) {
  const list = await (await request.get('/api/connections')).json() as { csrf: string };
  return { headers: { 'x-ax-admin-csrf': list.csrf, 'content-type': 'application/json' } };
}

test('a new folder is initialized from the connect screen, started and connected', async ({ page }) => {
  await page.goto('/');
  await expect(page.getByTestId('connect-screen')).toBeVisible();
  await page.getByTestId('env-init').click();
  const blade = page.getByTestId('init-blade');
  await expect(blade).toBeVisible();
  await chooseFolder(page, FOLDER);
  // Connect no IDE: the test computer has none to set up.
  await blade.getByLabel(/Let ax choose/).uncheck();
  await blade.getByLabel('Port', { exact: true }).fill(String(PORT));
  // No git hooks: --no-hooks, and the hooks folder gets no ax sync.
  await blade.getByLabel(/^Git hooks/).uncheck();
  const commands = blade.getByRole('region', { name: 'Commands' });
  // Only what MCP needs: no extras ticked, so no --with and no savings note.
  await expect(blade.getByTestId('init-mode-mcp')).toBeChecked();
  for (const extra of ['policy', 'stacks', 'savings', 'statusline']) await expect(blade.getByTestId(`init-extra-${extra}`)).not.toBeChecked();
  await expect(blade.getByTestId('init-global-note')).toHaveCount(0);
  await expect(commands).toContainText('ax init . --non-interactive --mode mcp --profile clean --no-hooks');
  await expect(commands).not.toContainText('--with');
  await expect(commands).toContainText('AX_INIT_IDES=none');
  await expect(commands).toContainText(`--port ${PORT}`);
  await expect(commands).not.toContainText('--force');
  // CLI only is the other half of the hard choice.
  await blade.getByTestId('init-mode-cli').check();
  await expect(commands).toContainText('ax init . --non-interactive --mode cli --profile clean --no-hooks');
  await blade.getByTestId('init-mode-mcp').check();
  // Extras come only when ticked: rules and skills open the profiles.
  await blade.getByTestId('init-extra-policy').check();
  await expect(commands).toContainText('--mode mcp --with policy --profile recommended');
  await blade.getByTestId('init-extra-savings').check();
  await expect(blade.getByTestId('init-global-note')).toContainText('savings hook');
  await blade.getByTestId('init-extras').evaluate((el) => el.scrollIntoView({ block: 'start' }));
  await shot(page, 'ax-admin-init-extras');
  await blade.getByTestId('init-extra-savings').uncheck();
  await blade.getByTestId('init-extra-policy').uncheck();
  await expect(commands).toContainText('ax init . --non-interactive --mode mcp --profile clean --no-hooks');
  await shot(page, 'ax-admin-init-blade');
  await blade.getByTestId('init-run').click();
  const output = blade.getByTestId('init-output');
  await expect(output).toContainText('Done.', { timeout: 120_000 });
  await expect(output).toContainText('AX Admin keeps it to connect and does not show it');
  await expect(output).not.toContainText('"token"');
  await output.scrollIntoViewIfNeeded();
  await shot(page, 'ax-admin-init-done');
  expect(existsSync(`${FOLDER}/.ax/ax.db`)).toBe(true);
  expect(existsSync(`${FOLDER}/.ax/remote-mcp.json`)).toBe(true);
  await expect(output).toContainText('Git hooks skipped (--no-hooks)');
  for (const hook of ['post-commit', 'post-merge', 'post-checkout']) {
    const file = `${FOLDER}/.git/hooks/${hook}`;
    expect(existsSync(file) ? readFileSync(file, 'utf8') : '').not.toContain('ax sync');
  }
  await blade.getByTestId('init-connect').click();
  await expect(page.getByRole('navigation', { name: 'Main navigation' })).toBeVisible({ timeout: 90_000 });
});

test('after a new ax is installed, the project asks for ax init and runs it on a click', async ({ page }) => {
  const stamp = `${FOLDER}/.ax/init-version`;
  const current = readFileSync(stamp, 'utf8');
  await page.goto('/#/system/environments');
  await expect(page.getByTestId('environments')).toBeVisible();
  await expect(page.getByTestId('init-due')).toHaveCount(0);
  writeFileSync(stamp, '2026.1.0');
  // On any page, not only on Environments.
  await page.goto('/#/shared/rules');
  await page.reload();
  const banner = page.getByTestId('init-due');
  await expect(banner).toContainText(`Run ax init for ${current}`, { timeout: 30_000 });
  await expect(banner).toContainText('last initialized with 2026.1.0');
  await page.goto('/#/system/environments');
  await expect(page.getByTestId('environments')).toContainText('ax init needed', { timeout: 30_000 });
  await shot(page, 'ax-admin-init-due');
  const config = readFileSync(`${FOLDER}/.ax/remote-mcp.json`, 'utf8');
  await banner.getByRole('button', { name: /^Run ax init in/ }).click();
  await expect(banner).toHaveCount(0, { timeout: 120_000 });
  await expect(page.getByTestId('environments')).not.toContainText('ax init needed');
  expect(readFileSync(stamp, 'utf8')).toBe(current);
  // The project keeps its choices: no git hooks were asked for, and serving is as it was.
  expect(existsSync(`${FOLDER}/.git/hooks/post-commit`)).toBe(false);
  expect(readFileSync(`${FOLDER}/.ax/remote-mcp.json`, 'utf8')).toBe(config);
});

test('an existing project is refused until re-run is ticked, and .ax stays as it is', async ({ page }) => {
  const config = readFileSync(`${FOLDER}/.ax/remote-mcp.json`, 'utf8');
  const dbBefore = statSync(`${FOLDER}/.ax/ax.db`).ino;
  await page.goto('/#/system/environments');
  await page.getByTestId('env-init').click();
  const blade = page.getByTestId('init-blade');
  await chooseFolder(page, FOLDER);
  await blade.getByLabel('Port', { exact: true }).fill(String(PORT));
  await blade.getByTestId('init-run').click();
  await expect(blade.getByRole('alert')).toContainText('already an ax project');
  // The option the message names sits under the folder, in view, with a Re-run button beside Initialize.
  await expect(blade.getByTestId('init-rerun')).toBeInViewport();
  await expect(page.getByTestId('init-rerun-run')).toBeVisible();
  await blade.getByLabel(/Re-run on an existing project/).check();
  await expect(page.getByTestId('init-rerun-run')).toHaveCount(0);
  // A re-run keeps the skills, rules and policy that are there: no extra ticked, --profile existing.
  await expect(blade.getByTestId('init-extra-policy')).not.toBeChecked();
  const commands = blade.getByRole('region', { name: 'Commands' });
  await expect(commands).toContainText('--profile existing');
  // Nor is a CLI-only project switched to MCP: the mode is left to what it saved.
  await expect(blade.getByTestId('init-mode-keep')).toBeChecked();
  await expect(commands).not.toContainText('--mode');
  await expect(commands).not.toContainText('--profile clean');
  await expect(commands).not.toContainText('--with');
  await shot(page, 'ax-admin-init-rerun');
  // Ticking rules and skills on an existing project offers Keep what is there first.
  await blade.getByTestId('init-extra-policy').check();
  await expect(blade.getByRole('radio', { name: /Keep what is there/ })).toBeChecked();
  await blade.getByRole('radio', { name: /Keep what is there/ }).scrollIntoViewIfNeeded();
  await shot(page, 'ax-admin-init-keep');
  await blade.getByTestId('init-extra-policy').uncheck();
  await blade.getByTestId('init-run').click();
  await expect(blade.getByTestId('init-output')).toContainText('Done.', { timeout: 120_000 });
  await expect(blade.getByTestId('init-output')).toContainText('is already there; ax keeps it as it is');
  expect(readFileSync(`${FOLDER}/.ax/remote-mcp.json`, 'utf8')).toBe(config);
  expect(statSync(`${FOLDER}/.ax/ax.db`).ino).toBe(dbBefore);
  await page.keyboard.press('Escape');
});

test('a local ax without a saved key connects with a key AX Admin makes', async ({ page, request }) => {
  const opts = await api(request);
  const list = await (await request.get('/api/connections')).json() as { connections: { id: string }[] };
  for (const c of list.connections) expect((await request.delete(`/api/connections/${c.id}`, opts)).ok()).toBe(true);
  await page.goto('/');
  await expect(page.getByTestId('connect-screen')).toBeVisible();
  const connect = page.getByTestId('local-connect').first();
  await expect(connect).toBeVisible({ timeout: 30_000 });
  await expect(page.getByTestId('connect-screen')).toContainText(FOLDER);
  await shot(page, 'ax-admin-connect-local');
  await connect.click();
  await expect(page.getByRole('navigation', { name: 'Main navigation' })).toBeVisible({ timeout: 120_000 });
  // The new connection keeps the project folder, so Start ax and Initialize need no path.
  const after = await (await request.get('/api/connections')).json() as { connections: { folder: string | null; auth: string }[] };
  expect(after.connections).toHaveLength(1);
  expect(after.connections[0]?.folder).toBe(FOLDER);
  expect(after.connections[0]?.auth).toBe('api_key');
});

async function control(request: APIRequestContext, action: 'start' | 'stop') {
  const opts = await api(request);
  const list = await (await request.get('/api/environments')).json() as { environments: { id: string; port: number }[] };
  const env = list.environments.find((e) => e.port === PORT);
  expect(env).toBeTruthy();
  const res = await request.post(`/api/environments/${env!.id}/${action}`, { ...opts, data: { confirm: true } });
  expect(res.ok()).toBe(true);
}

test('the banner comes while you stay on a page, and goes when ax is back by itself', async ({ page, request }) => {
  await page.goto('/#/shared/rules');
  await expect(page.getByRole('navigation', { name: 'Main navigation' })).toBeVisible({ timeout: 30_000 });
  await control(request, 'stop');
  // The watch looks every 10 s: no reload, no click.
  const banner = page.getByTestId('start-ax');
  await expect(banner).toContainText("ax isn't running", { timeout: 30_000 });
  await control(request, 'start');
  await expect(banner).toBeHidden({ timeout: 60_000 });
  await expect(page.getByRole('navigation', { name: 'Main navigation' })).toBeVisible();
});

test('when ax is not running, every page offers Start ax', async ({ page, request }) => {
  await control(request, 'stop');
  await page.goto('/#/shared/rules');
  const banner = page.getByTestId('start-ax');
  await expect(banner).toContainText("ax isn't running", { timeout: 30_000 });
  await expect(banner).toContainText(FOLDER);
  await expect(banner.locator('input')).toHaveCount(0);
  await shot(page, 'ax-admin-start-ax');
  await banner.getByTestId('start-ax-start').click();
  await expect(banner).toBeHidden({ timeout: 90_000 });
  await expect(page.getByRole('navigation', { name: 'Main navigation' })).toBeVisible();
});

test('a folder that was never initialized says so and offers Initialize', async ({ page, request }) => {
  const opts = await api(request);
  await page.setViewportSize({ width: 1600, height: 900 });
  const made = await request.post('/api/environments', { ...opts, data: { folder: BARE, port: PORT + 1, name: 'Bare folder' } });
  expect(made.ok()).toBe(true);
  await page.goto('/#/system/environments');
  const table = page.getByTestId('environments');
  await expect(table).toContainText('Not initialized');
  await expect(table.getByRole('button', { name: 'Initialize Bare folder' })).toBeVisible();
  await expect(table.getByRole('button', { name: 'Start Bare folder' })).toHaveCount(0);
  await shot(page, 'ax-admin-init-not-initialized');
  await table.getByRole('button', { name: 'Initialize Bare folder' }).click();
  await expect(page.getByTestId('init-folder')).toHaveAttribute('data-folder', BARE);
  await page.keyboard.press('Escape');
  expect(existsSync(`${BARE}/.ax`)).toBe(false);
});
