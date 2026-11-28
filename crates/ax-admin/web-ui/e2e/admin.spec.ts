import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';

// One story, in order, against one running ax-admin and a real headless Ax:
// first start, connecting, several environments, management, and removing
// everything again. Started by tools/ax-admin-e2e.sh.
test.describe.configure({ mode: 'serial' });

const env = (name: string): string => {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is not set; run tools/ax-admin-e2e.sh`);
  return value;
};
const ALPHA = env('AX_E2E_ALPHA_URL');
const BETA = env('AX_E2E_BETA_URL');
const ALPHA_DIR = env('AX_E2E_ALPHA_DIR');
const CONTEXT_KEY = env('AX_E2E_CONTEXT_KEY');
const ADMIN_KEY = env('AX_E2E_ADMIN_KEY');
const BETA_KEY = env('AX_E2E_BETA_KEY');

const nav = (page: Page) => page.getByRole('navigation', { name: 'Main navigation' });
const OVERVIEW = 'Between the agent, the codebase and the organisation.';
// Admin pages under their pillar-era names.
const ENVIRONMENT_PAGES = ['Index & sync', 'Files', 'Usage', 'Call log', 'Settings'];

// The story runs in Hardcore mode, so every page (Tools, Files, Call log) is
// reachable; the modes themselves have their own step.
test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    if (!window.sessionStorage.getItem('ax-e2e-mode-set')) {
      window.localStorage.setItem('ax-admin:mode', 'hardcore');
      window.sessionStorage.setItem('ax-e2e-mode-set', '1');
    }
  });
});
const connections = (page: Page) => page.getByRole('dialog', { name: 'Connections' });
// Visited pages stay mounted (hidden) and keep their results; look at the visible one.
const visible = (scope: Page | Locator) => ('goto' in scope ? scope.locator('.page-frame:not([hidden])') : scope);
const okResult = (scope: Page | Locator) => visible(scope).locator('[data-testid="tool-result"][data-outcome="ok"]');

// Documentation screenshots, written only when AX_E2E_SCREENSHOTS names a folder.
async function shot(page: Page, name: string) {
  const dir = process.env.AX_E2E_SCREENSHOTS;
  if (dir) await page.screenshot({ path: `${dir}/${name}.png` });
}

async function fillConnection(page: Page, url: string, key: string, name = '') {
  await page.getByLabel('Address').fill(url);
  await page.getByRole('textbox', { name: 'API key' }).fill(key);
  await page.getByLabel(/^Name/).fill(name);
}

async function addConnection(page: Page, url: string, key: string, name = '') {
  await page.getByRole('button', { name: 'Connections' }).click();
  await connections(page).getByRole('button', { name: 'Add connection' }).click();
  // The form takes the focus when the panel switches to it.
  await expect(page.getByLabel('Address')).toBeFocused();
  await fillConnection(page, url, key, name);
  await page.getByRole('button', { name: 'Save and connect' }).click();
  // Back in the list, the selected connection has the focus.
  await expect(connections(page).getByRole('option', { selected: true })).toBeFocused();
}

async function search(page: Page, query: string) {
  await page.goto('/#/search');
  await page.getByRole('searchbox', { name: 'Symbol search' }).fill(query);
  await page.getByRole('button', { name: 'Run', exact: true }).click();
  await expect(okResult(page)).toBeVisible();
  return okResult(page);
}

/** How often each tool was called on the environment, from its own call log. */
async function callCount(page: Page, tool: string): Promise<number> {
  await page.goto('/#/logging');
  await page.getByRole('searchbox', { name: 'Filter by tool' }).fill(tool);
  await page.getByRole('button', { name: 'Show', exact: true }).click();
  await expect(page.getByText(`The latest calls of ${tool}.`)).toBeVisible();
  // The list may show cached calls while the newest are fetched; wait for those.
  await expect(page.locator('[data-testid="call-log-body"][aria-busy="true"]')).toHaveCount(0);
  await expect(page.getByTestId('call-log').or(page.getByText('No calls recorded'))).toBeVisible();
  return page.getByTestId('call-log').locator('.log-row').count();
}

test('A1: first start shows only the connect screen', async ({ page }) => {
  await page.goto('/');
  await expect(page.getByTestId('connect-screen')).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Connect to an Ax environment' })).toBeVisible();
  await shot(page, 'ax-admin-connect');
  await expect(nav(page)).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Connections' })).toHaveCount(0);
  // A deep link does not get past it either.
  await page.goto('/#/operations');
  await expect(page.getByTestId('connect-screen')).toBeVisible();
  await expect(nav(page)).toHaveCount(0);
});

test('A2, A4, A5: an address and accepted credentials are required', async ({ page }) => {
  await page.goto('/');
  const connect = page.getByRole('button', { name: 'Connect', exact: true });
  await connect.click();
  await expect(page.getByRole('alert')).toHaveText('Enter the address of the Ax environment.');
  await expect(page.getByLabel('Address')).toHaveAttribute('aria-invalid', 'true');
  await page.getByLabel('Address').fill(ALPHA);
  await connect.click();
  await expect(page.getByRole('alert')).toHaveText('Enter the API key for this environment.');
  await expect(page.getByRole('textbox', { name: 'API key' })).toHaveAttribute('aria-invalid', 'true');
  await page.getByRole('textbox', { name: 'API key' }).fill('not-the-key');
  await connect.click();
  await expect(page.getByRole('alert')).toHaveText('The server rejected these credentials.');
  // A5: nothing listens at this address.
  await page.getByLabel('Address').fill('http://127.0.0.1:9/projects/alpha/mcp');
  await connect.click();
  await expect(page.getByRole('alert')).toHaveText('The server could not be reached. Check the address and your network.');
  // (A page that is not Ax, and a redirect, are covered by the Rust tests,
  // which can stand up such servers.)
  await expect(page.getByTestId('connect-screen')).toBeVisible();
  await page.reload();
  await expect(page.getByTestId('connect-screen')).toBeVisible();
});

test('A3: a valid address and key open the application', async ({ page }) => {
  await page.goto('/');
  await fillConnection(page, ALPHA, CONTEXT_KEY, 'Alpha read-only');
  await page.getByRole('button', { name: 'Test', exact: true }).click();
  await expect(page.getByRole('status')).toContainText(/Connected to .* with \d+ tools\./);
  await page.getByRole('button', { name: 'Connect', exact: true }).click();
  await expect(nav(page)).toBeVisible();
  await expect(page.getByRole('heading', { name: OVERVIEW, level: 1 })).toBeVisible();
  // The Overview shows the code pillar's live numbers.
  await expect(page.locator('.figure-label', { hasText: /^files$/ })).toBeVisible();
  await expect(page.getByTestId('active-name')).toHaveText('Alpha read-only');
  await expect(page.getByTestId('access-level')).toHaveText('read access');
  // E9: no management pages without the admin grant.
  for (const name of ENVIRONMENT_PAGES) {
    await expect(nav(page).getByRole('link', { name, exact: true })).toHaveCount(0);
  }
  await expect(nav(page).getByRole('link', { name: 'Tools', exact: true })).toBeVisible();
  // The Connections panel does not open by itself after the first connect.
  await expect(connections(page)).toHaveCount(0);
  // No key is shown or stored in the page.
  expect(await page.content()).not.toContain(CONTEXT_KEY);
  expect(await page.evaluate(() => JSON.stringify({ ...localStorage, ...sessionStorage }))).not.toContain(CONTEXT_KEY);
});

test('a page reload opens the saved environment without asking again', async ({ page }) => {
  // A8 proper (a process restart) is covered by the Rust tests; keys are kept
  // in memory in this run and would not survive a restart.
  await page.goto('/');
  await expect(page.getByRole('heading', { name: OVERVIEW, level: 1 })).toBeVisible();
  await expect(page.getByTestId('connect-screen')).toHaveCount(0);
});

test('search, the generic tool page and keyboard use of lists and tabs', async ({ page }) => {
  await expect(await search(page, 'remote_fixture')).toContainText('remote_fixture');

  await page.goto('/#/tools');
  const list = page.getByRole('listbox', { name: 'Tools' });
  // One tab stop; the arrow keys move the selection.
  await expect(list.locator('[tabindex="0"]')).toHaveCount(1);
  const first = list.getByRole('option').first();
  await first.focus();
  await page.keyboard.press('ArrowDown');
  await expect(list.getByRole('option').nth(1)).toHaveAttribute('aria-selected', 'true');
  await expect(list.getByRole('option').nth(1)).toBeFocused();
  // The selected row has a highlight and a border in the accent text colour.
  const style = await list.getByRole('option').nth(1).evaluate((row) => {
    const css = getComputedStyle(row);
    const probe = document.createElement('i');
    probe.style.color = 'var(--accent-text)';
    row.append(probe);
    const accent = getComputedStyle(probe).color;
    probe.remove();
    return { border: css.borderTopColor, width: css.borderTopWidth, background: css.backgroundColor, accent };
  });
  expect(style.width).toBe('1px');
  expect(style.border).toBe(style.accent);
  expect(style.background).not.toBe('rgba(0, 0, 0, 0)');

  await list.getByRole('option', { name: /^ax_status/ }).click();
  await page.getByRole('form', { name: 'ax_status' }).getByRole('button', { name: 'Run' }).click();
  await expect(okResult(page)).toContainText(/files/i);

  await page.goto('/#/nodes');
  const tabs = page.getByRole('tablist', { name: 'View' });
  await tabs.getByRole('tab', { name: 'Source' }).focus();
  // An arrow key moves the focus; it does not choose the tab (choosing asks the server).
  await page.keyboard.press('ArrowRight');
  await expect(tabs.getByRole('tab', { name: 'Callers' })).toBeFocused();
  await expect(tabs.getByRole('tab', { name: 'Source' })).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('Enter');
  await expect(tabs.getByRole('tab', { name: 'Callers' })).toHaveAttribute('aria-selected', 'true');
  await expect(page.getByRole('tabpanel')).toHaveAttribute('aria-labelledby', 'node-tab-ax_callers');
  await expect(page.getByRole('tabpanel')).toHaveAttribute('tabindex', '0');
});

test('A6, E9: more environments are added through the Connections button and switching changes what answers', async ({ page }) => {
  await page.goto('/');
  await addConnection(page, ALPHA, ADMIN_KEY, 'Alpha admin');
  await expect(connections(page).getByRole('option')).toHaveCount(2);
  await expect(connections(page).getByRole('option', { name: /Alpha admin/ })).toContainText('active');
  await connections(page).getByRole('button', { name: 'Done' }).click();

  await expect(page.getByTestId('active-name')).toHaveText('Alpha admin');
  await expect(page.getByTestId('access-level')).toHaveText('admin access');
  for (const name of ENVIRONMENT_PAGES) {
    await expect(nav(page).getByRole('link', { name, exact: true })).toBeVisible();
  }

  // A third environment: another project on the same server.
  await addConnection(page, BETA, BETA_KEY);
  await expect(connections(page).getByRole('option')).toHaveCount(3);
  await connections(page).getByRole('button', { name: 'Done' }).click();
  await expect(page.getByTestId('access-level')).toHaveText('read access');
  await expect(nav(page).getByRole('link', { name: 'Index & sync', exact: true })).toHaveCount(0);

  // Switch back to the admin connection.
  await page.getByRole('button', { name: 'Connections' }).click();
  await connections(page).getByRole('option', { name: /Alpha admin/ }).click();
  await connections(page).getByRole('button', { name: 'Switch to this' }).click();
  await expect(connections(page).getByRole('status')).toHaveText('Switched to Alpha admin.');
  await shot(page, 'ax-admin-connections');
  await connections(page).getByRole('button', { name: 'Done' }).click();
  await expect(page.getByTestId('active-name')).toHaveText('Alpha admin');
  await expect(page.getByTestId('access-level')).toHaveText('admin access');
});

test('a page that still shows another environment runs nothing and says why', async ({ page, context }) => {
  // (The project was indexed once from the command line when it was set up.)
  const rebuildsBefore = await callCount(page, 'ax_index');
  await page.goto('/#/operations');
  await expect(page.getByTestId('active-name')).toHaveText('Alpha admin');
  // Another window switches ax-admin to a different environment.
  const other = await context.newPage();
  await other.goto('/');
  await other.getByRole('button', { name: 'Connections' }).click();
  await connections(other).getByRole('option', { name: /Alpha read-only/ }).click();
  await connections(other).getByRole('button', { name: 'Switch to this' }).click();
  await expect(connections(other).getByRole('status')).toHaveText('Switched to Alpha read-only.');

  // This page still offers to rebuild "Alpha admin".
  await page.getByRole('region', { name: 'Rebuild index' }).getByRole('button', { name: 'Rebuild' }).click();
  await page.getByRole('dialog', { name: 'Rebuild index on Alpha admin?' }).getByRole('button', { name: 'Rebuild on Alpha admin' }).click();
  await expect(page.getByRole('alert')).toContainText('so this page now shows that one. Nothing was run.');
  await expect(page.getByTestId('active-name')).toHaveText('Alpha read-only');
  await expect(nav(page).getByRole('link', { name: 'Index & sync', exact: true })).toHaveCount(0);

  // Back to the admin connection; the refused rebuild never reached the server.
  await connections(other).getByRole('option', { name: /Alpha admin/ }).click();
  await connections(other).getByRole('button', { name: 'Switch to this' }).click();
  await expect(connections(other).getByRole('status')).toHaveText('Switched to Alpha admin.');
  await other.close();
  await page.reload();
  await expect(page.getByTestId('active-name')).toHaveText('Alpha admin');
  expect(await callCount(page, 'ax_index')).toBe(rebuildsBefore);
});

test('F1-F3, modes: rules and skills are lists with details, switches and palette entries', async ({ page }) => {
  await page.goto('/#/shared/skills');
  await expect(page.getByTestId('active-name')).toHaveText('Alpha admin');
  const skills = page.getByRole('listbox', { name: 'Skills' });
  await expect(skills.getByRole('option').first()).toBeVisible();
  const firstSkill = (await skills.getByRole('option').first().locator('.policy-row-title').textContent()) ?? '';
  await skills.getByRole('option').first().click();
  // The address names the skill, and its text is shown without typing a name.
  await expect(page).toHaveURL(new RegExp(`#/shared/skills/${firstSkill}$`));
  await expect(page.locator('.detail-title')).toHaveText(firstSkill);
  await expect(page.locator('.detail-body')).not.toBeEmpty();
  await shot(page, 'ax-admin-skills');

  await page.goto('/#/shared/rules');
  const rules = page.getByRole('listbox', { name: 'Rules' });
  const row = rules.getByRole('option').first();
  const id = (await row.locator('.policy-row-title').textContent()) ?? '';
  const toggle = row.getByRole('switch');
  await expect(toggle).toBeChecked();
  await toggle.click();
  await expect(page.getByRole('status').filter({ hasText: `${id} is off.` })).toBeVisible();
  // The server agrees: the rule is off when the list is read again.
  await page.reload();
  await expect(page.getByRole('listbox', { name: 'Rules' }).getByRole('option').filter({ has: page.locator('.policy-row-title', { hasText: new RegExp(`^${id}$`) }) }).getByRole('switch')).not.toBeChecked();
  await page.getByRole('listbox', { name: 'Rules' }).getByRole('option').filter({ has: page.locator('.policy-row-title', { hasText: new RegExp(`^${id}$`) }) }).getByRole('switch').click();
  await expect(page.getByRole('status').filter({ hasText: `${id} is on.` })).toBeVisible();

  // The palette finds a skill by name and opens it.
  await page.keyboard.press('ControlOrMeta+k');
  await page.getByRole('combobox', { name: 'Search commands' }).or(page.getByLabel('Search commands')).fill(firstSkill);
  await page.keyboard.press('Enter');
  await expect(page).toHaveURL(new RegExp(`#/shared/skills/${firstSkill}$`));

  // Novice hides editing and the expert pages; the switch stays.
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('radio', { name: /Novice/ }).click();
  await expect(page.getByRole('button', { name: 'Edit' })).toHaveCount(0);
  await expect(nav(page).getByRole('link', { name: 'Tools', exact: true })).toHaveCount(0);
  await expect(page.getByRole('listbox', { name: 'Skills' }).getByRole('switch').first()).toBeVisible();
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('radio', { name: /Hardcore/ }).click();
  await expect(nav(page).getByRole('link', { name: 'Tools', exact: true })).toBeVisible();
});

test('M1-M3: the vault lists memories without searching, and sessions show what agents did', async ({ page }) => {
  await page.goto('/#/memory/vault');
  await expect(page.getByTestId('active-name')).toHaveText('Alpha admin');
  // Add one through the page, then find it in the list without typing anything.
  await page.getByRole('button', { name: 'Add memory' }).click();
  const dialog = page.getByRole('dialog', { name: 'Add memory' });
  await dialog.getByLabel('Title').fill('E2E memory about the payment queue');
  await dialog.getByLabel(/^Text/).fill('We retry payments three times, then park them for a human.');
  await dialog.getByRole('button', { name: 'Remember' }).click();
  await expect(page.getByRole('status').filter({ hasText: 'is remembered' })).toBeVisible();
  const memories = page.getByRole('listbox', { name: 'Memories' });
  const row = memories.getByRole('option').filter({ hasText: 'E2E memory about the payment queue' });
  await expect(row).toBeVisible();
  await row.click();
  await expect(page.locator('.page-frame:not([hidden]) .detail-title')).toHaveText('E2E memory about the payment queue');
  await expect(page.locator('.page-frame:not([hidden]) .detail-body')).toContainText('park them for a human');
  await shot(page, 'ax-admin-vault');

  // Filter by words; then switch it off and forget it.
  await page.getByRole('searchbox', { name: 'Filter memories' }).fill('payment queue');
  await expect(memories.getByRole('option')).toHaveCount(1);
  await row.getByRole('switch').click();
  await expect(page.getByRole('status').filter({ hasText: 'is off' })).toBeVisible();
  await page.getByRole('button', { name: 'Forget' }).click();
  await page.getByRole('dialog', { name: /^Forget / }).getByRole('button', { name: 'Forget' }).click();
  await expect(page.getByRole('status').filter({ hasText: 'is forgotten' })).toBeVisible();
  await expect(memories.getByRole('option')).toHaveCount(0);
  await page.getByRole('searchbox', { name: 'Filter memories' }).fill('');

  // Sessions of the agents (admin): the page lists them, or says there are none yet.
  await page.goto('/#/memory/sessions');
  await expect(page.getByRole('heading', { name: 'Sessions', level: 1 })).toBeVisible();
  await expect(page.getByRole('listbox', { name: 'Sessions' }).or(page.getByText('No agent sessions yet.'))).toBeVisible();
});

test('settings: an admin changes project settings, sees what is unsaved, and is asked before leaving', async ({ page }) => {
  // docs/specs/remote-admin-settings/SPEC.md, behaviors 12-17.
  const shipFile = join(ALPHA_DIR, '.ax', 'ship.toml');
  const stored = () => (existsSync(shipFile) ? readFileSync(shipFile, 'utf8') : '');
  const language = () => JSON.parse(readFileSync(join(ALPHA_DIR, 'ax.json'), 'utf8')).reviews.commentLanguage;
  const settingsCalls = () => page.evaluate(() => performance.getEntriesByType('resource').filter((e) => e.name.endsWith('/tools/ax_settings')).length);
  await page.goto('/');
  await nav(page).getByRole('link', { name: 'Settings', exact: true }).click();
  await expect(page).toHaveURL(/#\/system\/settings$/);
  await expect(page.getByRole('heading', { name: 'Settings', level: 1 })).toBeVisible();
  const sections = page.getByRole('navigation', { name: 'Settings sections' });
  const bar = page.getByRole('region', { name: 'Unsaved changes' });
  await expect(sections.getByRole('button', { name: 'Agent output' })).toHaveAttribute('aria-current', 'true');
  // (`ax init` seeds this project with MCP output off; the value itself is the server's.)
  await expect(page.getByRole('switch', { name: 'MCP output' })).toBeVisible();
  await expect(bar).toHaveCount(0);

  // The filter finds a setting in another section.
  await page.getByRole('searchbox', { name: 'Filter settings' }).fill('branch');
  const branch = page.getByRole('textbox', { name: 'Target branch', exact: true });
  await expect(branch).toHaveValue('main');
  await expect(page.getByRole('textbox', { name: 'Test runner', exact: true })).toHaveCount(0);
  await page.getByRole('searchbox', { name: 'Filter settings' }).fill('no such setting');
  await expect(page.getByText('No setting matches')).toBeVisible();
  await page.getByRole('button', { name: 'Clear filter' }).click();

  // A value the server refuses: nothing is saved and the row says why.
  await sections.getByRole('button', { name: 'Ship' }).click();
  await branch.fill('my branch');
  await expect(bar).toContainText('1 unsaved change');
  await expect(page.locator('[data-setting="ship.target_branch"]')).toContainText('modified');
  await bar.getByRole('button', { name: 'Save changes' }).click();
  await expect(page.locator('[data-setting="ship.target_branch"]').getByRole('alert')).toHaveText(/Must be a git branch name/);
  await expect(bar).toContainText('Nothing was saved.');
  await expect(branch).toHaveValue('my branch');
  expect(stored()).not.toContain('my branch');

  // Leaving asks first; Cancel keeps the page and the edit.
  await nav(page).getByRole('link', { name: 'Tools', exact: true }).click();
  const leave = page.getByRole('dialog', { name: 'Leave without saving?' });
  await expect(leave).toContainText('1 unsaved change on Alpha admin will be lost.');
  await leave.getByRole('button', { name: 'Cancel' }).click();
  await expect(page).toHaveURL(/#\/system\/settings$/);
  await expect(branch).toHaveValue('my branch');

  // Two changes in two sections are saved with one request.
  await branch.fill('develop');
  await sections.getByRole('button', { name: /^Reviews/ }).click();
  await page.getByRole('combobox', { name: 'Review comment language', exact: true }).selectOption('nl');
  await expect(bar).toContainText('2 unsaved changes');
  await expect(sections.getByRole('button', { name: /^Ship/ })).toContainText('1');
  await shot(page, 'ax-admin-settings');
  const callsBefore = await settingsCalls();
  await bar.getByRole('button', { name: 'Save changes' }).click();
  await expect(page.getByText('Saved 2 settings on Alpha admin.')).toBeVisible();
  await expect(bar).toHaveCount(0);
  expect((await settingsCalls()) - callsBefore).toBe(1);
  expect(stored()).toContain('target_branch = "develop"');
  expect(language()).toBe('nl');

  // The saved values are what the environment answers after a reload.
  await page.reload();
  await sections.getByRole('button', { name: 'Ship' }).click();
  await expect(branch).toHaveValue('develop');

  // A dependent row follows the provider, and Discard drops the edit.
  await sections.getByRole('button', { name: 'PR provider' }).click();
  await expect(page.getByRole('textbox', { name: 'Organization', exact: true })).toBeVisible();
  await page.getByRole('combobox', { name: 'PR provider', exact: true }).selectOption('github');
  await expect(page.getByRole('textbox', { name: 'Organization', exact: true })).toHaveCount(0);
  await bar.getByRole('button', { name: 'Discard' }).click();
  await expect(page.getByRole('combobox', { name: 'PR provider', exact: true })).toHaveValue('azure_devops');
  await expect(bar).toHaveCount(0);

  // Back to the defaults with the row's own button, then leave with an unsaved edit.
  await sections.getByRole('button', { name: 'Ship' }).click();
  await page.getByRole('button', { name: 'Set Target branch back to the default' }).click();
  await sections.getByRole('button', { name: /^Reviews/ }).click();
  await page.getByRole('button', { name: 'Set Review comment language back to the default' }).click();
  await bar.getByRole('button', { name: 'Save changes' }).click();
  await expect(page.getByText('Saved 2 settings on Alpha admin.')).toBeVisible();
  expect(stored()).toContain('target_branch = "main"');
  await page.getByRole('combobox', { name: 'Review comment language', exact: true }).selectOption('de');
  await nav(page).getByRole('link', { name: 'Tools', exact: true }).click();
  await leave.getByRole('button', { name: 'Leave' }).click();
  await expect(page).toHaveURL(/#\/tools$/);
  expect(language()).toBe('en');
  // The page stays open in the background; leaving dropped the edit.
  await nav(page).getByRole('link', { name: 'Settings', exact: true }).click();
  await expect(page.getByRole('combobox', { name: 'Review comment language', exact: true })).toHaveValue('en');
  await expect(bar).toHaveCount(0);

  // Status is read-only and says where the other settings live.
  await sections.getByRole('button', { name: 'Status' }).click();
  await expect(page.getByRole('region', { name: 'Status' })).toContainText('Managed on the machine itself');
  await expect(page.getByRole('region', { name: 'Status' }).locator('input, select, [role="switch"]')).toHaveCount(0);

  // This browser: the experience mode, kept in the browser only.
  await sections.getByRole('button', { name: 'This browser' }).click();
  const modes = page.getByRole('radiogroup', { name: 'Experience mode' });
  await expect(modes.getByRole('radio', { name: /Hardcore/ })).toHaveAttribute('aria-checked', 'true');
  const calls = await settingsCalls();
  await modes.getByRole('radio', { name: /Pro/ }).click();
  await expect(modes.getByRole('radio', { name: /Pro/ })).toHaveAttribute('aria-checked', 'true');
  await expect(nav(page).getByRole('link', { name: 'Tools', exact: true })).toHaveCount(0);
  expect(await settingsCalls()).toBe(calls);
  await modes.getByRole('radio', { name: /Hardcore/ }).click();
  await expect(nav(page).getByRole('link', { name: 'Tools', exact: true })).toBeVisible();
});

test('access: an admin adds a member and a client, sees a new token once, and takes it all back', async ({ page }) => {
  // docs/specs/remote-admin-access/SPEC.md, slice A.
  await page.goto('/#/system/settings');
  const sections = page.getByRole('navigation', { name: 'Settings sections' });
  await sections.getByRole('button', { name: 'Users & roles' }).click();
  const team = page.getByRole('region', { name: 'Users & roles' });
  await expect(team).toContainText('whole machine behind Alpha admin');

  // The form says what is missing; an API key is no owner and cannot hand out ownership.
  await team.getByRole('button', { name: 'Add member' }).click();
  const add = page.getByRole('dialog', { name: 'Add member' });
  await add.getByRole('button', { name: 'Add member' }).click();
  await expect(add.getByRole('alert')).toHaveText('Enter a name.');
  await add.getByLabel('Name').fill('Eve Example');
  await expect(add.getByRole('checkbox', { name: 'Owner' })).toBeDisabled();
  await add.getByRole('checkbox', { name: 'Admin' }).check();
  await add.getByRole('button', { name: 'Add member' }).click();
  await expect(add).toHaveCount(0);
  const eve = team.locator('[data-member="Eve Example"]');
  await expect(eve).toContainText('active');
  await expect(eve.getByRole('checkbox', { name: 'Admin' })).toBeChecked();

  // A role change is a draft until it is saved.
  await eve.getByRole('checkbox', { name: 'Member', exact: true }).uncheck();
  await eve.getByRole('button', { name: 'Save roles' }).click();
  await expect(eve.getByRole('button', { name: 'Save roles' })).toHaveCount(0);
  await expect(eve.getByRole('checkbox', { name: 'Member', exact: true })).not.toBeChecked();

  // A client for her, and its token: shown once.
  await sections.getByRole('button', { name: 'Clients & tokens' }).click();
  const clients = page.getByRole('region', { name: 'Clients & tokens' });
  await clients.getByRole('button', { name: 'Add client' }).click();
  const addClient = page.getByRole('dialog', { name: 'Add client' });
  await addClient.getByLabel('Name').fill('Eve CLI');
  await addClient.getByLabel('Application').selectOption('cli');
  await addClient.getByLabel('Member').selectOption({ label: 'Eve Example' });
  await addClient.getByRole('button', { name: 'Add client' }).click();
  const card = clients.locator('[data-client="Eve CLI"]');
  await expect(card).toContainText('CLI · Eve Example');
  await expect(card.getByRole('checkbox', { name: 'memory:write' })).toBeChecked();
  await expect(card).toContainText('No token issued.');
  await card.getByRole('button', { name: 'Issue token' }).click();
  const shown = page.getByRole('dialog', { name: 'New token for Eve CLI' });
  await expect(shown).toContainText('It is shown once');
  const token = await shown.getByRole('textbox', { name: 'New token' }).inputValue();
  expect(token).toMatch(/^axc_[0-9a-f]{64}$/);
  await shot(page, 'ax-admin-access-token');
  await shown.getByRole('button', { name: 'I have stored it' }).click();
  await expect(shown).toHaveCount(0);
  // Afterwards only its first characters exist anywhere in the page or its storage.
  await expect(card.getByRole('list', { name: 'Tokens of Eve CLI' })).toContainText(`${token.slice(0, 12)}…`);
  expect(await page.content()).not.toContain(token);
  expect(await page.evaluate(() => JSON.stringify({ ...localStorage, ...sessionStorage }))).not.toContain(token);
  await page.reload();
  await sections.getByRole('button', { name: 'Clients & tokens' }).click();
  await expect(card.getByRole('list', { name: 'Tokens of Eve CLI' })).toContainText('active');
  expect(await page.content()).not.toContain(token);
  await shot(page, 'ax-admin-access-clients');

  // Revoking asks first and names the environment; Cancel changes nothing.
  await card.getByRole('button', { name: 'Revoke', exact: true }).click();
  const revoke = page.getByRole('dialog', { name: 'Revoke this token?' });
  await expect(revoke).toContainText('lose access to Alpha admin at once');
  await revoke.getByRole('button', { name: 'Cancel' }).click();
  await expect(card.getByRole('list', { name: 'Tokens of Eve CLI' })).toContainText('active');
  await card.getByRole('button', { name: 'Revoke', exact: true }).click();
  await revoke.getByRole('button', { name: 'Revoke token' }).click();
  await expect(card.getByRole('list', { name: 'Tokens of Eve CLI' })).toContainText('revoked');
  await expect(card.getByRole('button', { name: 'Rotate' })).toBeDisabled();

  // Replication: nothing has registered in this sandbox.
  await sections.getByRole('button', { name: 'Replication' }).click();
  await expect(page.getByRole('region', { name: 'Replication' })).toContainText('No node has registered.');

  // Removing the member takes her client along.
  await sections.getByRole('button', { name: 'Users & roles' }).click();
  await eve.getByRole('button', { name: 'Remove' }).click();
  const remove = page.getByRole('dialog', { name: 'Remove Eve Example?' });
  await expect(remove).toContainText('This cannot be undone.');
  await remove.getByRole('button', { name: 'Remove member' }).click();
  await expect(eve).toHaveCount(0);
  await sections.getByRole('button', { name: 'Clients & tokens' }).click();
  await expect(clients.getByRole('list', { name: 'Clients' })).toBeVisible();
  await expect(card).toHaveCount(0);
});

test('api keys: an admin makes a key, sees it once, uses it at once, changes its access and removes it', async ({ page, request }) => {
  // docs/specs/remote-admin-access/SPEC.md, slice B.
  const connect = (url: string, key: string) => request.post(url, {
    headers: { authorization: `Bearer ${key}`, accept: 'application/json, text/event-stream' },
    data: { jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocolVersion: '2025-11-25', capabilities: {}, clientInfo: { name: 'e2e', version: '1' } } },
  });
  const toolsOf = async (key: string): Promise<string[]> => {
    const opened = await connect(ALPHA, key);
    const session = opened.headers()['mcp-session-id'] ?? '';
    const listed = await request.post(ALPHA, {
      headers: { authorization: `Bearer ${key}`, accept: 'application/json, text/event-stream', 'mcp-session-id': session, 'mcp-protocol-version': '2025-11-25' },
      data: { jsonrpc: '2.0', id: 2, method: 'tools/list' },
    });
    const body = await listed.json() as { result: { tools: { name: string }[] } };
    return body.result.tools.map((tool) => tool.name);
  };
  const configFile = () => readFileSync(env('AX_E2E_REMOTE_CONFIG'), 'utf8');
  const before = JSON.parse(configFile()) as Record<string, unknown>;

  await page.goto('/#/system/settings');
  const sections = page.getByRole('navigation', { name: 'Settings sections' });
  await sections.getByRole('button', { name: 'API keys' }).click();
  const panel = page.getByRole('region', { name: 'API keys' });
  await expect(panel).toContainText('applies at once, without a restart');
  await expect(panel).toContainText('Only keys of the project alpha can be changed here.');

  // This project's keys only; the key of this connection is protected.
  const keys = panel.getByRole('list', { name: 'Keys' });
  await expect(keys.locator('[data-key]')).toHaveCount(2);
  await expect(keys.locator('[data-key="beta"]')).toHaveCount(0);
  const own = keys.locator('[data-key="admin"]');
  await expect(own).toContainText('This connection');
  await expect(own.getByRole('radio', { name: /^Admin/ })).toHaveAttribute('aria-checked', 'true');
  await expect(own.getByRole('radio', { name: /^Read & write/ })).toBeDisabled();
  await expect(own.getByRole('button', { name: 'Remove' })).toBeDisabled();
  await expect(keys.locator('[data-key="context"]').getByRole('radio', { name: /^Read\b(?! &)/ })).toHaveAttribute('aria-checked', 'true');

  // The form says what is wrong before anything is sent.
  await panel.getByRole('button', { name: 'New key' }).click();
  const form = page.getByRole('dialog', { name: 'New API key' });
  await form.getByRole('button', { name: 'Create key' }).click();
  await expect(form.getByRole('alert')).toHaveText('Enter a name for the key.');
  await form.getByLabel('Name').fill('my key');
  await form.getByRole('button', { name: 'Create key' }).click();
  await expect(form.getByRole('alert')).toHaveText('Use letters, digits, - and _ only.');
  await form.getByLabel('Name').fill('admin');
  await form.getByRole('button', { name: 'Create key' }).click();
  await expect(form.getByRole('alert')).toHaveText('A key with this name already exists.');
  await form.getByLabel('Name').fill('ci-runner');
  await form.getByRole('radio', { name: /^Read & write/ }).click();
  await form.getByRole('button', { name: 'Create key' }).click();

  // The key is shown once.
  const shown = page.getByRole('dialog', { name: 'New key ci-runner' });
  await expect(shown).toContainText('It is shown once');
  const key = await shown.getByRole('textbox', { name: 'New API key' }).inputValue();
  expect(key).toMatch(/^axk_[0-9a-f]{64}$/);
  if (process.env.AX_E2E_SCREENSHOTS) await page.waitForTimeout(400); // the dialog fades in
  await shot(page, 'ax-admin-api-key-new');
  await shown.getByRole('button', { name: 'I have stored it' }).click();
  await expect(shown).toHaveCount(0);
  const card = keys.locator('[data-key="ci-runner"]');
  await expect(card.getByRole('radio', { name: /^Read & write/ })).toHaveAttribute('aria-checked', 'true');
  expect(await page.content()).not.toContain(key);
  expect(await page.evaluate(() => JSON.stringify({ ...localStorage, ...sessionStorage }))).not.toContain(key);
  await page.reload();
  await sections.getByRole('button', { name: 'API keys' }).click();
  await expect(card).toBeVisible();
  expect(await page.content()).not.toContain(key);
  await shot(page, 'ax-admin-api-keys');
  // At phone width nothing is cut off or scrolls sideways.
  const desktop = page.viewportSize();
  await page.setViewportSize({ width: 375, height: 812 });
  await expect(card).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  expect(await card.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await card.scrollIntoViewIfNeeded();
  await shot(page, 'ax-admin-api-keys-phone');
  if (desktop) await page.setViewportSize(desktop);

  // It works on the running server at once: for alpha, with write, and not for beta.
  expect((await connect(ALPHA, key)).status()).toBe(200);
  expect((await connect(BETA, key)).status()).toBe(403);
  expect(await toolsOf(key)).toContain('ax_remember');
  expect(await toolsOf(key)).not.toContain('ax_index');
  // The file has the new entry, only its hash, and everything else as it was.
  const saved = JSON.parse(configFile()) as Record<string, unknown> & { api_keys: Record<string, unknown>[] };
  expect(configFile()).not.toContain(key);
  expect(saved.api_keys.map((k) => k.id)).toEqual(['context', 'admin', 'beta', 'ci-runner']);
  expect(saved.api_keys[3]).toMatchObject({ id: 'ci-runner', projects: ['alpha'], write: true });
  expect(String(saved.api_keys[3]?.sha256)).toMatch(/^[0-9a-f]{64}$/);
  for (const field of ['public_url', 'oauth', 'projects']) expect(saved[field]).toEqual(before[field]);

  // Admin access asks first; Cancel changes nothing.
  await card.getByRole('radio', { name: /^Admin/ }).click();
  await card.getByRole('button', { name: 'Save access' }).click();
  const grant = page.getByRole('dialog', { name: 'Give ci-runner admin access?' });
  await expect(grant).toContainText('on Alpha admin');
  await grant.getByRole('button', { name: 'Cancel' }).click();
  expect(await toolsOf(key)).not.toContain('ax_index');
  await card.getByRole('button', { name: 'Save access' }).click();
  await grant.getByRole('button', { name: 'Give admin access' }).click();
  await expect(card.getByRole('button', { name: 'Save access' })).toHaveCount(0);
  await expect(card.getByRole('radio', { name: /^Admin/ })).toHaveAttribute('aria-checked', 'true');
  expect(await toolsOf(key)).toContain('ax_index');

  // Down to read only: a draft until it is saved.
  await card.getByRole('radio', { name: /^Read\b(?! &)/ }).click();
  expect(await toolsOf(key)).toContain('ax_index');
  await card.getByRole('button', { name: 'Save access' }).click();
  await expect(card.getByRole('button', { name: 'Save access' })).toHaveCount(0);
  const reduced = await toolsOf(key);
  expect(reduced).not.toContain('ax_index');
  expect(reduced).not.toContain('ax_remember');

  // Removing asks first and names the environment; afterwards the key is refused.
  await card.getByRole('button', { name: 'Remove' }).click();
  const remove = page.getByRole('dialog', { name: 'Remove the key ci-runner?' });
  await expect(remove).toContainText('connects to Alpha admin with this key is refused');
  await remove.getByRole('button', { name: 'Cancel' }).click();
  expect((await connect(ALPHA, key)).status()).toBe(200);
  await card.getByRole('button', { name: 'Remove' }).click();
  await remove.getByRole('button', { name: 'Remove key' }).click();
  await expect(card).toHaveCount(0);
  expect((await connect(ALPHA, key)).status()).toBe(401);
  // The admin's own connection is still open, and the file is back to its three keys.
  await expect(keys.locator('[data-key]')).toHaveCount(2);
  expect((JSON.parse(configFile()) as { api_keys: { id: string }[] }).api_keys.map((k) => k.id)).toEqual(['context', 'admin', 'beta']);
  // The key reached neither process log.
  for (const log of ['AX_E2E_REMOTE_LOG', 'AX_E2E_ADMIN_LOG']) expect(readFileSync(env(log), 'utf8')).not.toContain(key);
});

test('replication: an admin makes this node a Primary, reads its credential, stops, starts and removes it', async ({ page, request }) => {
  // docs/specs/remote-admin-access/SPEC-C.md. The headless build has no replication:
  // there the section shows the trusted nodes only.
  const full = process.env.AX_E2E_FULL_BUILD === '1';
  await page.goto('/#/system/settings');
  const sections = page.getByRole('navigation', { name: 'Settings sections' });
  await sections.getByRole('button', { name: 'Replication' }).click();
  const panel = page.getByRole('region', { name: 'Replication' });
  const node = panel.getByTestId('this-node');
  if (!full) {
    await expect(panel).toContainText('No node has registered.');
    await expect(node).toHaveCount(0);
    return;
  }
  const token = env('AX_E2E_REPLICATION_TOKEN');
  const controlKey = env('AX_E2E_REPLICATION_CONTROL');
  // The service's own local control address, as the Command Center on that machine uses it.
  const service = async (port: number): Promise<number | null> => {
    try {
      return (await request.post(`http://127.0.0.1:${port}/managed/status`, { headers: { authorization: `Bearer ${controlKey}` }, timeout: 2000 })).status();
    } catch {
      return null;
    }
  };
  const settingsFile = join(ALPHA_DIR, '.ax', 'command-center-node.json');
  const savedPort = () => (JSON.parse(readFileSync(settingsFile, 'utf8')) as { port: number }).port;

  await expect(node).toContainText('Replication is not set up for this project.');
  await expect(node).toContainText('not set up');
  expect(existsSync(settingsFile)).toBe(false);

  // The form refuses a port that cannot work before anything is sent.
  await node.getByRole('button', { name: 'Make this a Primary' }).click();
  const form = page.getByRole('dialog', { name: 'Make this a Primary' });
  await expect(form.getByLabel('Who can connect')).toHaveValue('');
  await form.getByLabel('Port').fill('80');
  await form.getByRole('button', { name: 'Start as Primary' }).click();
  await expect(form.getByRole('alert')).toHaveText('Use a port from 1024 to 65535.');
  expect(existsSync(settingsFile)).toBe(false);
  await form.getByLabel('Port').fill('');
  await form.getByRole('button', { name: 'Start as Primary' }).click();
  await expect(form).toHaveCount(0);

  // It runs: the card says so, and the real service answers on that machine.
  await expect(node).toContainText('Primary · This computer only');
  await expect(node.getByText('running', { exact: true })).toBeVisible();
  const port = savedPort();
  expect(await service(port)).toBe(200);
  expect(readFileSync(settingsFile, 'utf8')).not.toContain(token);
  await shot(page, 'ax-admin-replication-node');

  // The credential is shown on request, and stays out of the page afterwards.
  await node.getByRole('button', { name: 'Show credential' }).click();
  const shown = page.getByRole('dialog', { name: 'Replication credential of this node' });
  expect(await shown.getByRole('textbox', { name: 'Replication credential' }).inputValue()).toBe(token);
  await shown.getByRole('button', { name: 'I have stored it' }).click();
  await expect(shown).toHaveCount(0);
  expect(await page.content()).not.toContain(token);
  expect(await page.content()).not.toContain(controlKey);
  expect(await page.evaluate(() => JSON.stringify({ ...localStorage, ...sessionStorage }))).not.toContain(token);

  // Phone width: nothing is cut off.
  const desktop = page.viewportSize();
  await page.setViewportSize({ width: 375, height: 812 });
  await expect(node).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  expect(await node.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  if (desktop) await page.setViewportSize(desktop);

  // A reload reads the same state from the server: the service belongs to no page.
  await page.reload();
  await sections.getByRole('button', { name: 'Replication' }).click();
  await expect(node.getByText('running', { exact: true })).toBeVisible();

  // Stop asks first; Cancel leaves it running.
  await node.getByRole('button', { name: 'Stop' }).click();
  const stop = page.getByRole('dialog', { name: 'Stop replication?' });
  await expect(stop).toContainText('on Alpha admin');
  await stop.getByRole('button', { name: 'Cancel' }).click();
  expect(await service(port)).toBe(200);
  await node.getByRole('button', { name: 'Stop' }).click();
  await stop.getByRole('button', { name: 'Stop replication' }).click();
  await expect(node.getByText('stopped', { exact: true })).toBeVisible();
  expect(await service(port)).toBeNull();
  expect(existsSync(settingsFile)).toBe(true);

  // Start again with the saved settings.
  await node.getByRole('button', { name: 'Start', exact: true }).click();
  await expect(node.getByText('running', { exact: true })).toBeVisible();
  expect(await service(savedPort())).toBe(200);

  // Remove asks first, stops the service and deletes the settings.
  const running = savedPort();
  await node.getByRole('button', { name: 'Remove' }).click();
  const remove = page.getByRole('dialog', { name: 'Remove replication from this project?' });
  await expect(remove).toContainText("The project's own memories, rules and skills stay.");
  await remove.getByRole('button', { name: 'Remove replication' }).click();
  await expect(node).toContainText('Replication is not set up for this project.');
  expect(existsSync(settingsFile)).toBe(false);
  expect(await service(running)).toBeNull();
  // Neither credential reached a process log.
  for (const log of ['AX_E2E_REMOTE_LOG', 'AX_E2E_ADMIN_LOG']) {
    const text = readFileSync(env(log), 'utf8');
    expect(text).not.toContain(token);
    expect(text).not.toContain(controlKey);
  }
});

test('E6, E9: every operation asks first, runs on the environment, and its new code is found there only', async ({ page }) => {
  // New code appears in the alpha project on the server.
  writeFileSync(join(ALPHA_DIR, 'added.rs'), 'pub fn added_while_testing() -> u32 { 7 }\n');
  const syncsBefore = await callCount(page, 'ax_sync');
  const rebuildsBefore = await callCount(page, 'ax_index');

  await page.goto('/#/operations');
  const sync = page.getByRole('region', { name: 'Sync' });
  await sync.getByRole('button', { name: 'Sync' }).click();
  // The question names the environment; Cancel sends nothing.
  const ask = page.getByRole('dialog', { name: 'Sync on Alpha admin?' });
  await expect(ask).toBeVisible();
  await ask.getByRole('button', { name: 'Cancel' }).click();
  await expect(ask).toHaveCount(0);
  await expect(sync.getByRole('button', { name: 'Sync' })).toBeFocused();

  const rebuild = page.getByRole('region', { name: 'Rebuild index' });
  await rebuild.getByRole('button', { name: 'Rebuild' }).click();
  const askRebuild = page.getByRole('dialog', { name: 'Rebuild index on Alpha admin?' });
  await expect(askRebuild).toContainText('Rebuilding clears the index first');
  await page.keyboard.press('Escape');
  await expect(askRebuild).toHaveCount(0);
  // Nothing reached the environment so far.
  expect(await callCount(page, 'ax_sync')).toBe(syncsBefore);
  expect(await callCount(page, 'ax_index')).toBe(rebuildsBefore);
  // (Whether the new file is findable yet is not asserted here: a running Ax
  // watches its projects and may have picked it up by itself.)

  await page.goto('/#/operations');
  await page.getByRole('region', { name: 'Sync' }).getByRole('button', { name: 'Sync' }).click();
  await page.getByRole('dialog', { name: 'Sync on Alpha admin?' }).getByRole('button', { name: 'Sync on Alpha admin' }).click();
  // Focus goes back to the button that asked, also while the operation runs.
  await expect(page.getByRole('region', { name: 'Sync' }).getByRole('button', { name: 'Sync' })).toBeFocused();
  await expect(okResult(page.getByRole('region', { name: 'Sync' }))).toContainText(/Synced \d+ file/);
  await shot(page, 'ax-admin-operations');

  await page.getByRole('region', { name: 'Rebuild index' }).getByRole('button', { name: 'Rebuild' }).click();
  await page.getByRole('dialog', { name: 'Rebuild index on Alpha admin?' }).getByRole('button', { name: 'Rebuild on Alpha admin' }).click();
  await expect(okResult(page.getByRole('region', { name: 'Rebuild index' }))).toBeVisible({ timeout: 120_000 });

  await page.getByRole('region', { name: 'Reload policy' }).getByRole('button', { name: 'Reload' }).click();
  await page.getByRole('dialog', { name: 'Reload policy on Alpha admin?' }).getByRole('button', { name: 'Reload on Alpha admin' }).click();
  await expect(okResult(page.getByRole('region', { name: 'Reload policy' }))).toBeVisible({ timeout: 120_000 });

  // E6: after the sync and the rebuild the new symbol is in the index, and
  // exactly one call of each reached the environment.
  await expect(await search(page, 'added_while_testing')).toContainText('added.rs');
  expect(await callCount(page, 'ax_sync')).toBe(syncsBefore + 1);
  await shot(page, 'ax-admin-logging');
  expect(await callCount(page, 'ax_index')).toBe(rebuildsBefore + 1);

  await page.goto('/#/files');
  await expect(okResult(page)).toContainText('added.rs');

  // The Tools page asks before an index-changing tool as well.
  await page.goto('/#/tools');
  await page.getByRole('option', { name: /^ax_index/ }).click();
  await page.getByRole('form', { name: 'ax_index' }).getByRole('button', { name: 'Run' }).click();
  await expect(page.getByRole('dialog', { name: 'Run ax_index on Alpha admin?' })).toBeVisible();
  await page.keyboard.press('Escape');
  expect(await callCount(page, 'ax_index')).toBe(rebuildsBefore + 1);

  // A6: the other environment answers for itself. Its project has no such file.
  await page.getByRole('button', { name: 'Connections' }).click();
  await connections(page).getByRole('option', { name: /beta/ }).click();
  await connections(page).getByRole('button', { name: 'Switch to this' }).click();
  await connections(page).getByRole('button', { name: 'Done' }).click();
  await expect(page.getByTestId('active-name')).toHaveText('127.0.0.1 / beta');
  await expect((await search(page, 'added_while_testing')).getByText('added.rs')).toHaveCount(0);
  await expect(await search(page, 'remote_fixture')).toContainText('remote_fixture');
});

test('A7: removing connections deletes them, another one becomes active, and the last removal returns to the connect screen', async ({ page }) => {
  await page.goto('/');
  const remove = async (name: RegExp) => {
    await page.getByRole('button', { name: 'Connections' }).click();
    await connections(page).getByRole('option', { name }).click();
    await connections(page).getByRole('button', { name: 'Remove', exact: true }).click();
    const ask = page.getByRole('dialog', { name: /^Remove / });
    await expect(ask).toContainText('Its saved credential is deleted');
    await ask.getByRole('button', { name: 'Remove', exact: true }).click();
  };
  // beta is active; removing it activates the first remaining connection.
  await remove(/beta/);
  await expect(connections(page).getByRole('option')).toHaveCount(2);
  // The focus is on a row that is still there, not on the page body.
  await expect(connections(page).locator('[role="option"][tabindex="0"]')).toBeFocused();
  await expect(connections(page).getByRole('option', { name: /Alpha read-only/ })).toContainText('active');
  await connections(page).getByRole('button', { name: 'Done' }).click();
  await expect(page.getByTestId('active-name')).toHaveText('Alpha read-only');
  await expect(page.getByTestId('access-level')).toHaveText('read access');

  await remove(/Alpha read-only/);
  await expect(connections(page).getByRole('option')).toHaveCount(1);
  await connections(page).getByRole('button', { name: 'Done' }).click();
  await expect(page.getByTestId('active-name')).toHaveText('Alpha admin');

  await remove(/Alpha admin/);
  await expect(page.getByTestId('connect-screen')).toBeVisible();
  await expect(nav(page)).toHaveCount(0);
  await page.reload();
  await expect(page.getByTestId('connect-screen')).toBeVisible();
});
