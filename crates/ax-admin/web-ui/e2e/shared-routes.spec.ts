import { existsSync, readFileSync } from 'node:fs';
import { expect, test, type APIRequestContext, type Page } from '@playwright/test';

// What colleagues share reaches you by three routes: the repository, a shared
// global location (a team policy git repo cloned by `ax init --shared-policy`,
// and a synced folder added here) and a shared ax server AX Admin pulls from.
// Run with tools/ax-admin-shared-routes-e2e.sh AX AX_ADMIN.
test.describe.configure({ mode: 'serial' });

const env = (k: string) => process.env[k] ?? '';
const TEAM_URL = env('AX_E2E_ROUTES_TEAM_URL');
const TEAM_KEY = env('AX_E2E_ROUTES_TEAM_KEY');
const TEAM_PID = Number(env('AX_E2E_ROUTES_TEAM_PID'));
const MY_URL = env('AX_E2E_ROUTES_MY_URL');
const MY_KEY = env('AX_E2E_ROUTES_MY_KEY');
const MY_ROOT = env('AX_E2E_ROUTES_MY_ROOT');
const DRIVE = env('AX_E2E_ROUTES_DRIVE');
const ADMIN_HOME = env('AX_E2E_ROUTES_ADMIN_HOME');
test.skip(!TEAM_URL || !MY_URL, 'run through tools/ax-admin-shared-routes-e2e.sh');

const shot = async (page: Page, name: string) => {
  const dir = process.env.AX_E2E_SCREENSHOTS;
  if (!dir) return;
  await page.waitForTimeout(700);
  await page.screenshot({ path: `${dir}/${name}.png` });
};

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => window.localStorage.setItem('ax-admin:mode', 'pro'));
});

async function headers(request: APIRequestContext) {
  const list = await (await request.get('/api/connections')).json() as { csrf: string };
  return { 'x-ax-admin-csrf': list.csrf, 'content-type': 'application/json' };
}

const panel = (page: Page) => page.getByRole('region', { name: 'Shared with you' });
/** The panel is closed by default, below one line; open it (the one of the page now shown) to see the shared items. */
async function openShared(page: Page) {
  const kind = /#\/shared\/(rules|skills|agents)/.exec(page.url())?.[1]?.replace(/s$/, '') ?? 'rule';
  const toggle = page.locator(`.shared-policy--${kind}`).getByTestId('shared-policy-toggle');
  await expect(toggle).toBeVisible();
  if ((await toggle.getAttribute('aria-expanded')) !== 'true') await toggle.click();
  await expect(toggle).toHaveAttribute('aria-expanded', 'true');
}

test('your ax and the team server are saved connections; yours stays in use', async ({ request }) => {
  const h = await headers(request);
  const team = await request.post('/api/connections', { headers: h, data: { name: 'Team ax', url: TEAM_URL, auth: { type: 'api_key', key: TEAM_KEY } } });
  expect(team.ok(), await team.text()).toBeTruthy();
  const mine = await request.post('/api/connections', { headers: h, data: { name: 'My project', url: MY_URL, auth: { type: 'api_key', key: MY_KEY } } });
  expect(mine.ok(), await mine.text()).toBeTruthy();
  const list = await (await request.get('/api/shared-servers')).json() as { servers: { name: string; active: boolean; enabled: boolean }[] };
  expect(list.servers.map((s) => [s.name, s.active, s.enabled])).toEqual(expect.arrayContaining([['Team ax', false, false], ['My project', true, false]]));
  // No CSRF token, no change.
  const bare = await request.put(`/api/shared-servers/${encodeURIComponent('x')}`, { data: { enabled: true } });
  expect(bare.status()).toBe(403);
});

test('the team repo from ax init --shared-policy shows as a global route, private policy never', async ({ page }) => {
  await page.goto('/#/shared/rules');
  await openShared(page);
  const shared = panel(page);
  await expect(shared).toBeVisible();
  const tabs = shared.getByRole('button', { name: /^global-tabs, Global: team-policy/ });
  await expect(tabs).toBeVisible();
  await expect(shared).not.toContainText('secret-rule');
  await expect(shared).not.toContainText('old-rule');
  // Your own rule with the same id wins: the conflict shows which side is in effect.
  await expect(tabs).toContainText('Conflict');
  await tabs.click();
  const blade = page.getByTestId('shared-item-blade');
  await expect(blade).toContainText('The shared global location team-policy');
  await expect(blade).toContainText('Last synced');
  await expect(blade).toContainText('Not in use: read-only until you adopt it');
  await blade.getByRole('button', { name: 'Compare with the other version' }).click();
  const compare = page.getByTestId('shared-conflict-blade');
  await expect(compare.getByText('In effect', { exact: true })).toHaveCount(1);
  await expect(compare).toContainText('Indent with two spaces.');
  await shot(page, 'ax-admin-shared-routes-conflict');
  await page.keyboard.press('Escape');
});

test('a synced folder and the team server are added under Sources', async ({ page }) => {
  await page.goto('/#/shared/rules');
  // Closed, the card is one line: the project's own rules come first.
  const toggle = page.locator('.shared-policy--rule').getByTestId('shared-policy-toggle');
  await expect(toggle).toHaveAttribute('aria-expanded', 'false');
  await expect(panel(page).getByRole('list', { name: 'Shared rules' })).toHaveCount(0);
  await expect(panel(page)).toContainText(/\d+ rules/);
  await expect(panel(page)).not.toContainText('Reading…');
  await shot(page, 'ax-admin-shared-routes-closed');
  await panel(page).getByTestId('shared-sources-open').click();
  const blade = page.getByTestId('shared-sources-blade');
  await expect(blade).toContainText('team-policy');
  // The drive is listed at once; nothing inside it is read until asked (macOS may prompt).
  await expect(blade.getByRole('button', { name: /Google Drive \(team@example\.test\)/ })).toBeVisible();
  await expect(blade.getByRole('list', { name: 'Found on this computer' })).toHaveCount(0);
  await blade.getByTestId('shared-source-scan').click();
  // The folder on the synced drive is found, not typed.
  const found = blade.getByRole('list', { name: 'Found on this computer' });
  await expect(found).toContainText('team-notes');
  await expect(found).toContainText('Google Drive (team@example.test)');
  await expect(found).toContainText('1 rule');
  await expect(blade.getByRole('button', { name: /Google Drive \(team@example\.test\)/ })).toBeVisible();
  await shot(page, 'ax-admin-shared-routes-found');
  await found.getByRole('button', { name: 'Add team-notes' }).click();
  await expect(blade.getByRole('list', { name: 'Locations' })).toContainText('team-notes');
  await expect(blade.getByRole('list', { name: 'Found on this computer' })).toHaveCount(0);
  // A credential in an address is refused and never stored.
  await blade.getByLabel('Folder or git address').fill('https://ada:hunter2@git.example.test/team.git');
  await blade.getByTestId('shared-source-add').click();
  await expect(blade.getByRole('alert')).toContainText(/credential|password|token/i);
  expect(readFileSync(`${env('AX_E2E_ROUTES_MY_HOME')}/.ax/shared-sources.json`, 'utf8').includes('hunter2') || false).toBe(false);
  // A folder is chosen by clicking through, not typed.
  await blade.getByTestId('shared-source-browse').click();
  const picker = page.getByTestId('folder-picker');
  await expect(picker).toContainText('Choose the shared folder');
  await picker.getByRole('button', { name: 'Go to a path' }).click();
  await picker.getByTestId('folder-picker-path').fill(DRIVE);
  await picker.getByRole('button', { name: 'Go', exact: true }).click();
  await picker.getByTestId('folder-picker-choose').click();
  await expect(blade.getByLabel('Folder or git address')).toHaveValue(DRIVE);
  // The team server: pull its policy.
  const servers = blade.getByRole('list', { name: 'Servers' });
  await servers.getByRole('checkbox', { name: 'Team ax' }).click();
  await expect(servers.getByRole('checkbox', { name: 'Team ax' })).toBeChecked({ timeout: 20_000 });
  await expect(servers).toContainText(/Synced just now/);
  await expect(servers).toContainText('3 items');
  await expect(servers.getByRole('checkbox', { name: 'My project' })).toBeDisabled();
  await shot(page, 'ax-admin-shared-routes-sources');
  await page.keyboard.press('Escape');
  await expect(blade).toBeHidden();
  const raw = readFileSync(`${ADMIN_HOME}/shared-servers.json`, 'utf8');
  expect(raw).not.toContain(TEAM_KEY);
});

test('all three routes in one overview, with a filter and badges', async ({ page }) => {
  await page.goto('/#/shared/rules');
  await openShared(page);
  const shared = panel(page);
  await expect(shared.getByRole('button', { name: /^drive-commits, Global: team-notes/ })).toBeVisible();
  await expect(shared.getByRole('button', { name: /^team-style, Shared by server Team ax/ })).toBeVisible();
  await shot(page, 'ax-admin-shared-routes-rules');
  await shared.getByRole('button', { name: /^Servers/ }).click();
  await expect(shared.getByRole('button', { name: /^team-style/ })).toBeVisible();
  await expect(shared.getByRole('button', { name: /^global-tabs/ })).toHaveCount(0);
  await page.goto('/#/shared/agents');
  await openShared(page);
  const agents = panel(page);
  await expect(agents.getByRole('button', { name: /^repo-helper, Repository, Shared by Ada Colleague/ })).toBeVisible();
  await expect(agents.getByRole('button', { name: /^global-helper, Global: team-policy/ })).toBeVisible();
  await expect(agents.getByRole('button', { name: /^team-reviewer, Shared by server Team ax/ })).toBeVisible();
  await shot(page, 'ax-admin-shared-routes-agents');
});

test('adopting a server agent writes it into the project; a clash asks first', async ({ page }) => {
  await page.goto('/#/shared/agents');
  await openShared(page);
  const agents = panel(page);
  await agents.getByRole('button', { name: /^team-reviewer, Shared by server Team ax/ }).click();
  const blade = page.getByTestId('shared-item-blade');
  await expect(blade).toContainText('The shared ax server Team ax');
  await shot(page, 'ax-admin-shared-routes-item');
  await blade.getByTestId('shared-adopt').click();
  await expect(panel(page).getByText('team-reviewer adopted into')).toBeVisible();
  const file = `${MY_ROOT}/.agents/agents/team-reviewer.md`;
  expect(existsSync(file)).toBe(true);
  expect(readFileSync(file, 'utf8')).toContain('List the risky changes first');
  // A global rule whose id the project already has: never replaced without asking.
  await page.goto('/#/shared/rules');
  await openShared(page);
  await panel(page).getByRole('button', { name: /^global-tabs, Global: team-policy/ }).click();
  const rule = page.getByTestId('shared-item-blade');
  await rule.getByTestId('shared-adopt').click();
  const dialog = page.getByRole('alertdialog').or(page.getByRole('dialog', { name: /Replace/ }));
  await expect(dialog).toContainText('Replace');
  await shot(page, 'ax-admin-shared-routes-replace');
  await dialog.getByRole('button', { name: 'Cancel' }).click();
  expect(readFileSync(`${MY_ROOT}/.agents/rules/global-tabs.mdc`, 'utf8')).toContain('two spaces');
  await page.keyboard.press('Escape');
});

test('with the server gone, its items still show from the cache', async ({ page, request }) => {
  process.kill(TEAM_PID, 'SIGTERM');
  await expect.poll(async () => {
    try { await fetch(TEAM_URL.replace(/\/projects\/.*/, '/health')); return 'up'; } catch { return 'down'; }
  }).toBe('down');
  const list = await (await request.get('/api/shared-servers')).json() as { servers: { name: string; id: string }[] };
  const team = list.servers.find((s) => s.name === 'Team ax')!;
  const sync = await request.post(`/api/shared-servers/${team.id}/sync`, { headers: await headers(request) });
  expect(sync.ok()).toBeTruthy();
  const after = await sync.json() as { error: string | null; items: number };
  expect(after.error).toBeTruthy();
  expect(after.items).toBe(3);
  await page.goto('/#/shared/skills');
  await openShared(page);
  await expect(panel(page).getByRole('button', { name: /^team-deploy, Shared by server Team ax/ })).toBeVisible();
});
