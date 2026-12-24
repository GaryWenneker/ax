import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { homedir, tmpdir, userInfo } from 'node:os';
import { createServer, type AddressInfo } from 'node:net';
import { join } from 'node:path';
import { expect, test, type Locator, type Page, type Request } from '@playwright/test';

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
  // The form fills in a server it finds on this computer while the field is empty. When that answer
  // lands between the two steps of a fill (select, then insert), the field holds both addresses: fill
  // until it holds this one. Seen in 1 of 10 runs on a Mac under load.
  const address = page.getByLabel('Address');
  await expect(async () => {
    await address.fill(url);
    await expect(address).toHaveValue(url, { timeout: 500 });
  }).toPass();
  await page.getByRole('textbox', { name: 'API key' }).fill(key);
  await page.getByLabel(/^Name/).fill(name);
}

async function addConnection(page: Page, url: string, key: string, name = '') {
  await page.getByRole('button', { name: 'Connections', exact: true }).click();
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

// ---------- Focus lap (docs/specs/admin-focus-lap/SPEC.md) ----------
const LAP = 'focus-lap';
const TYPING = 'input:not([type=checkbox],[type=radio],[type=range],[type=file],[type=color],[type=button],[type=submit],[type=reset],[type=hidden],[type=image]), textarea';

/**
 * Focuses every visible text box on the screen, one after the other, and says
 * which of them did not get exactly one lap on a box with a border.
 */
async function sweepLaps(page: Page): Promise<{ checked: number; wrong: string[] }> {
  return page.evaluate(({ lap, typing }) => {
    const wrong: string[] = [];
    let checked = 0;
    for (const el of document.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>(typing)) {
      if (!el.checkVisibility() || el.disabled) continue;
      if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
      el.focus();
      if (document.activeElement !== el) continue;
      checked += 1;
      const hosts: Element[] = [];
      for (let node: Element | null = el; node; node = node.parentElement) {
        if (node.getAnimations().some((a) => a instanceof CSSAnimation && a.animationName === lap)) hosts.push(node);
      }
      const name = `${el.tagName.toLowerCase()}.${el.className || '-'} "${el.getAttribute('aria-label') ?? el.getAttribute('placeholder') ?? el.id}"`;
      const host = hosts[0];
      if (!host) wrong.push(`${name}: no lap`);
      else if (hosts.length > 1) wrong.push(`${name}: ${hosts.length} laps at once`);
      else if (parseFloat(getComputedStyle(host).borderTopWidth) <= 0) wrong.push(`${name}: the lap is on a box without a border (${host.className})`);
    }
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    return { checked, wrong };
  }, { lap: LAP, typing: TYPING });
}

/** The names of the lap animations on the focused element and the boxes around it. */
const lapsAtFocus = (page: Page) => page.evaluate((lap) => {
  let count = 0;
  for (let node: Element | null = document.activeElement; node; node = node.parentElement) {
    count += node.getAnimations().filter((a) => a instanceof CSSAnimation && a.animationName === lap).length;
  }
  return count;
}, LAP);

test('A1: first start shows only the connect screen', async ({ page }) => {
  await page.goto('/');
  await expect(page.getByTestId('connect-screen')).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Connect to an Ax environment' })).toBeVisible();
  await shot(page, 'ax-admin-connect');
  await expect(nav(page)).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Connections', exact: true })).toHaveCount(0);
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
  // An address AX Admin cannot make a key for. For an Ax on this computer that it can
  // restart, such as ALPHA here, Connect without a key makes the key (init.spec.ts).
  await page.getByLabel('Address').fill('https://ax.example.test/projects/alpha/mcp');
  await connect.click();
  await expect(page.getByRole('alert')).toHaveText('Enter the API key for this environment.');
  await expect(page.getByRole('textbox', { name: 'API key' })).toHaveAttribute('aria-invalid', 'true');
  await page.getByLabel('Address').fill(ALPHA);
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
  await page.getByRole('button', { name: 'Connections', exact: true }).click();
  await connections(page).getByRole('option', { name: /Alpha admin/ }).click();
  await connections(page).getByRole('button', { name: 'Switch to this' }).click();
  await expect(connections(page).getByRole('status')).toHaveText('Switched to Alpha admin.');
  await shot(page, 'ax-admin-connections');
  await connections(page).getByRole('button', { name: 'Done' }).click();
  await expect(page.getByTestId('active-name')).toHaveText('Alpha admin');
  await expect(page.getByTestId('access-level')).toHaveText('admin access');
});

test('a switch made in this window is not announced as one of another window', async ({ page }) => {
  // Calls of a page can still be on their way, or wait their turn, when this window switches: ax-admin
  // then refuses them, as it does after a switch in another window. Seen on CI in step A6. Here two
  // reads of the Overview for "Alpha admin" are held back and let go after the switch.
  const held: Request[] = [];
  const go: (() => void)[] = [];
  await page.route('**/api/remote/tools/**', async (route) => {
    const read = /\/ax_(status|rules|skill|logs|memory_manage|specs|sessions)$/.test(route.request().url());
    if (read && held.length < 2) {
      held.push(route.request());
      await new Promise<void>((letGo) => go.push(letGo));
    }
    await route.continue();
  });
  await page.goto('/');
  await expect(page.getByTestId('active-name')).toHaveText('Alpha admin');
  await expect.poll(() => go.length).toBe(2);

  // The first read goes on when the panel loads the connections again after the switch, and that
  // answer waits until the refused read has made the window ask a second time: the order in which
  // the window is still loading its own change when it hears of it.
  let armed = false;
  let lists = 0;
  let askedAgain!: () => void;
  const again = new Promise<void>((done) => { askedAgain = done; });
  await page.route('**/api/connections', async (route) => {
    if (armed && route.request().method() === 'GET') {
      lists += 1;
      if (lists === 1) {
        go[0]!();
        await Promise.race([again, new Promise((r) => setTimeout(r, 5_000))]);
      } else {
        askedAgain();
      }
    }
    await route.continue();
  });
  const notice = page.getByRole('alert').filter({ hasText: 'Another window switched' });
  await page.getByRole('button', { name: 'Connections', exact: true }).click();
  await connections(page).getByRole('option', { name: /Alpha read-only/ }).click();
  armed = true;
  await connections(page).getByRole('button', { name: 'Switch to this' }).click();
  expect((await held[0]!.response())?.status()).toBe(409);
  await expect(connections(page).getByRole('status')).toHaveText('Switched to Alpha read-only.');
  expect(lists, 'the refused read made the window load the connections again').toBeGreaterThanOrEqual(2);
  await connections(page).getByRole('button', { name: 'Done' }).click();
  await expect(page.getByTestId('active-name')).toHaveText('Alpha read-only');
  await expect(notice).toHaveCount(0);

  // The second read goes on now that the window shows "Alpha read-only": a call of an environment
  // the window has left.
  const before = lists;
  go[1]!();
  expect((await held[1]!.response())?.status()).toBe(409);
  await expect.poll(() => lists).toBeGreaterThan(before);
  await expect(page.getByTestId('active-name')).toHaveText('Alpha read-only');
  await expect(notice).toHaveCount(0);

  // Back to the admin connection.
  await page.getByRole('button', { name: 'Connections', exact: true }).click();
  await connections(page).getByRole('option', { name: /Alpha admin/ }).click();
  await connections(page).getByRole('button', { name: 'Switch to this' }).click();
  await expect(connections(page).getByRole('status')).toHaveText('Switched to Alpha admin.');
  await connections(page).getByRole('button', { name: 'Done' }).click();
  await expect(page.getByTestId('active-name')).toHaveText('Alpha admin');
  await expect(notice).toHaveCount(0);
});

test('a page that still shows another environment runs nothing and says why', async ({ page, context }) => {
  // (The project was indexed once from the command line when it was set up.)
  const rebuildsBefore = await callCount(page, 'ax_index');
  await page.goto('/#/operations');
  await expect(page.getByTestId('active-name')).toHaveText('Alpha admin');
  // Another window switches ax-admin to a different environment.
  const other = await context.newPage();
  await other.goto('/');
  await other.getByRole('button', { name: 'Connections', exact: true }).click();
  await connections(other).getByRole('option', { name: /Alpha read-only/ }).click();
  await connections(other).getByRole('button', { name: 'Switch to this' }).click();
  await expect(connections(other).getByRole('status')).toHaveText('Switched to Alpha read-only.');

  // This page still offers to rebuild "Alpha admin". It can also hear of the switch by itself
  // first: a live change makes it read again, that read is refused for the same reason, and the
  // page moves to the other environment with the same notice. The dialog is then gone before the
  // click, so the rebuild is asked only while the notice is not there yet.
  const notice = page.getByRole('alert').filter({ hasText: 'so this page now shows that one. Nothing was run.' });
  const rebuild = page.getByRole('region', { name: 'Rebuild index' }).getByRole('button', { name: 'Rebuild' });
  const confirm = page.getByRole('dialog', { name: 'Rebuild index on Alpha admin?' }).getByRole('button', { name: 'Rebuild on Alpha admin' });
  await expect(async () => {
    if (!(await notice.isVisible())) {
      if (!(await confirm.isVisible())) await rebuild.click({ timeout: 2_000 });
      await confirm.click({ timeout: 2_000 });
    }
    await expect(notice).toBeVisible({ timeout: 2_000 });
  }).toPass();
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
  const find = page.getByRole('combobox', { name: 'Search commands' }).or(page.getByLabel('Search commands'));
  // With the word "skill": a page can carry the name of a skill (the page Capture, the skill capture),
  // and the palette lists the page first.
  await find.fill(`${firstSkill} skill`);
  // Enter on the search field itself: in 3 of about 15 runs the key reached another element while the
  // palette stayed open with the skill selected (evidence/12/fix-batch.md, Part 2, FB-P5).
  await find.press('Enter');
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

test('nested plans: plans are rows under their spec, open as documents and have their own address', async ({ page }) => {
  // docs/specs/admin-nested-plans/SPEC.md, scenarios N1-N9 and M4. The sandbox seeds "Billing"
  // with the plans "Ledger" and "Other ledger" (two revisions), and "Search" without a plan.
  await page.goto('/#/policy/specs');
  await expect(page.getByTestId('active-name')).toHaveText('Alpha admin');
  const list = page.getByRole('listbox', { name: 'Specs' });
  const titles = list.getByRole('option').locator('.policy-row-title');
  const rowOf = (title: string) => list.getByRole('option').filter({ has: page.locator('.policy-row-title', { hasText: new RegExp(`^${title}$`) }) });
  const detail = visible(page).locator('.spec-detail');
  const PLAN_ADDRESS = /#\/policy\/specs\/billing%2Fplan%2Fledger-alt$/;

  // N1: each plan is a row directly under its spec.
  await expect(titles).toHaveText(['Search', 'Billing', 'Ledger', 'Other ledger']);
  const count = rowOf('Billing').locator('.admin-badge', { hasText: /^2 plans$/ });
  await expect(count).toBeVisible();
  await expect(rowOf('Search').locator('.admin-badge', { hasText: /plan/ })).toHaveCount(0);
  await expect(rowOf('Search').getByRole('button')).toHaveCount(0);
  await expect(rowOf('Other ledger').locator('.policy-row-sub')).toHaveText('ledger-alt · v2');
  // M4: the new badges are square outline chips with an icon.
  const status = rowOf('Other ledger').locator('.admin-badge', { hasText: /^draft$/ });
  for (const badge of [count, status]) {
    await expect(badge.locator('.badge-icon')).toHaveCount(1);
    expect(await badge.evaluate((el) => getComputedStyle(el).borderRadius)).toBe('0px');
  }

  // N2: the chevron hides and shows the plans, and the choice survives a reload.
  const toggle = rowOf('Billing').getByRole('button', { name: /the plans of Billing$/ });
  await expect(toggle).toHaveAttribute('aria-expanded', 'true');
  await toggle.click();
  await expect(titles).toHaveText(['Search', 'Billing']);
  await expect(toggle).toHaveAttribute('aria-expanded', 'false');
  await page.reload();
  await expect(titles).toHaveText(['Search', 'Billing']);
  await toggle.click();
  await expect(titles).toHaveText(['Search', 'Billing', 'Ledger', 'Other ledger']);
  // Opening and closing the plans did not open the spec. Arriving opened the first spec on screen
  // (docs/specs/admin-multiselect/SPEC.md revision 3, F1 and F12), not Billing or one of its plans.
  await expect(list.getByRole('option', { selected: true })).toHaveCount(1);
  await expect(rowOf('Search')).toHaveAttribute('aria-selected', 'true');
  await expect(rowOf('Billing')).toHaveAttribute('aria-selected', 'false');

  // N3: a plan opens as its own document, read-only, at its own address.
  await rowOf('Other ledger').click();
  await expect(rowOf('Other ledger')).toHaveAttribute('aria-selected', 'true');
  await expect(rowOf('Billing')).toHaveAttribute('aria-selected', 'false');
  await expect(list.getByRole('option', { selected: true })).toHaveCount(1);
  await expect(detail.locator('.detail-title')).toHaveText('Other ledger');
  await expect(detail.locator('.detail-badges .admin-badge', { hasText: /^Plan$/ })).toBeVisible();
  await expect(detail.locator('.detail-body')).toContainText('then check the total');
  await expect(detail.getByRole('button', { name: 'Edit' })).toHaveCount(0);
  await expect(detail.getByRole('button', { name: /^Approve/ })).toHaveCount(0);
  await expect(page).toHaveURL(PLAN_ADDRESS);
  await shot(page, 'ax-admin-nested-plans');

  // N4: the plan has its own history, and an older revision can be read.
  await detail.getByRole('radio', { name: 'History (2)' }).click();
  const ticks = detail.locator('.spec-tick');
  await expect(ticks).toHaveCount(2);
  await expect(ticks.nth(0).locator('.spec-tick-title')).toContainText('v2');
  await expect(ticks.nth(1).locator('.spec-tick-title')).toContainText('v1');
  await expect(ticks.getByRole('button', { name: 'Approve' })).toHaveCount(0);
  await ticks.nth(1).getByRole('button', { name: 'Read' }).click();
  await expect(detail.getByText('You are reading v1, not the latest.')).toBeVisible();
  await expect(detail.locator('.detail-body')).toContainText('Record it another way.');
  await expect(detail.locator('.detail-body')).not.toContainText('then check the total');

  // N5: the header leads back to the spec, which can be edited where the plan could not.
  await detail.getByRole('button', { name: 'Billing', exact: true }).click();
  await expect(detail.locator('.detail-title')).toHaveText('Billing');
  await expect(rowOf('Billing')).toHaveAttribute('aria-selected', 'true');
  await expect(page).toHaveURL(/#\/policy\/specs\/billing$/);
  await expect(detail.getByRole('button', { name: 'Edit' })).toBeVisible();

  // N6: the address of a plan opens its collapsed spec.
  await toggle.click();
  await expect(titles).toHaveText(['Search', 'Billing']);
  await page.goto('/#/policy/specs/billing%2Fplan%2Fledger-alt');
  await expect(rowOf('Other ledger')).toHaveAttribute('aria-selected', 'true');
  await expect(detail.locator('.detail-title')).toHaveText('Other ledger');
  await page.reload();
  await expect(rowOf('Other ledger')).toHaveAttribute('aria-selected', 'true');
  // Opening the plan opened its spec for good: the plans stay in sight on the way back.
  await detail.getByRole('button', { name: 'Billing', exact: true }).click();
  await expect(rowOf('Billing')).toHaveAttribute('aria-selected', 'true');
  await expect(titles).toHaveText(['Search', 'Billing', 'Ledger', 'Other ledger']);
  await rowOf('Other ledger').click();
  // The plan is the open document before the keys are used on its spec.
  await expect(rowOf('Other ledger')).toHaveAttribute('aria-selected', 'true');

  // N8: the arrow keys collapse and expand a spec, and Enter opens a plan.
  await rowOf('Billing').focus();
  await page.keyboard.press('ArrowLeft');
  await expect(titles).toHaveText(['Search', 'Billing']);
  // The open plan went out of sight, so its spec is the open document now.
  await expect(rowOf('Billing')).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('ArrowRight');
  await expect(titles).toHaveText(['Search', 'Billing', 'Ledger', 'Other ledger']);
  await rowOf('Ledger').focus();
  await page.keyboard.press('Enter');
  await expect(detail.locator('.detail-title')).toHaveText('Ledger');
  await expect(page).toHaveURL(/#\/policy\/specs\/billing%2Fplan%2Fledger$/);

  // N7: the filter finds a plan by its name and shows it under its spec.
  const filter = page.getByRole('searchbox', { name: 'Filter specs' });
  await filter.fill('other');
  await expect(titles).toHaveText(['Billing', 'Other ledger']);
  // The filter holds the spec open, so its chevron is switched off and collapses nothing.
  await expect(toggle).toHaveAttribute('aria-disabled', 'true');
  // A person can still press it; forced, because the test tool does not click what is switched off.
  await toggle.click({ force: true });
  await rowOf('Billing').focus();
  await page.keyboard.press('ArrowLeft');
  await expect(titles).toHaveText(['Billing', 'Other ledger']);
  await filter.fill('billing');
  await expect(titles).toHaveText(['Billing', 'Ledger', 'Other ledger']);
  await expect(toggle).toHaveAttribute('aria-disabled', 'false');
  await filter.fill('');
  await expect(titles).toHaveText(['Search', 'Billing', 'Ledger', 'Other ledger']);

  // N9: a plan that does not exist selects nothing.
  await page.goto('/#/policy/specs/billing%2Fplan%2Fmissing');
  await expect(titles).toHaveText(['Search', 'Billing', 'Ledger', 'Other ledger']);
  await expect(list.getByRole('option', { selected: true })).toHaveCount(0);
  await expect(visible(page).locator('.detail-placeholder')).toBeVisible();
});

test('links: [[names]] in a rule are links, and Link relates two items in both directions', async ({ page }) => {
  await page.goto('/#/shared/skills');
  await expect(page.getByTestId('active-name')).toHaveText('Alpha admin');
  const skill = (await page.getByRole('listbox', { name: 'Skills' }).getByRole('option').first().locator('.policy-row-title').textContent()) ?? '';
  expect(skill).not.toBe('');

  // A page stays mounted after leaving it, so only the one on screen counts.
  const title = page.locator('.detail-title').filter({ visible: true });
  const body = page.locator('.detail-body').filter({ visible: true });
  const create = async (id: string, body: string) => {
    await page.getByRole('button', { name: 'New rule' }).click();
    await page.locator('#edit-id').fill(id);
    // A rule needs a trigger, a file pattern or "always applied".
    await page.locator('#edit-triggers').fill('e2e-link-story');
    await page.locator('#edit-body').fill(body);
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(page.getByRole('status').filter({ hasText: `${id} is saved.` })).toBeVisible();
    await expect(title).toHaveText(id);
  };
  await page.goto('/#/shared/rules');
  await create('e2e-link-a', `# A\n\nSee [[${skill}]], [[skills/${skill}|the skill]] and [[e2e-no-such-item]].${' A long line of text that does not fit in the dialog.'.repeat(8)}\n\nNot a link: \`[[${skill}]]\`\n`);
  // A known name is a link to that item; an unknown one is plain, without brackets.
  await expect(body.getByRole('link', { name: skill, exact: true })).toHaveAttribute('href', `#/shared/skills/${encodeURIComponent(skill)}`);
  await expect(body.getByRole('link', { name: 'the skill', exact: true })).toHaveAttribute('href', `#/shared/skills/${encodeURIComponent(skill)}`);
  await expect(body.locator('.md-link--missing')).toHaveText('e2e-no-such-item (no rule or skill with this name)');
  await expect(body.locator('code')).toHaveText(`[[${skill}]]`);
  await expect(body.getByRole('link')).toHaveCount(2);

  await create('e2e-link-b', '# B\n\nNothing related yet.\n');
  await expect(body.getByRole('link')).toHaveCount(0);
  await page.getByRole('button', { name: 'Link', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: 'Link e2e-link-b' });
  await dialog.getByLabel('Filter rules and skills').fill('e2e-link');
  // The item itself is not offered.
  await expect(dialog.getByRole('button', { name: /e2e-link-/ })).toHaveCount(1);
  // A long description is cut off in its row; it does not push the dialog off the screen.
  const sub = dialog.locator('.admin-row-sub');
  expect(await sub.evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(true);
  // On a narrow window the whole dialog stays on screen.
  const view = page.viewportSize() ?? { width: 1280, height: 800 };
  await page.setViewportSize({ width: 600, height: view.height });
  const box = (await dialog.boundingBox()) ?? { x: -1, width: 0 };
  expect(box.x).toBeGreaterThanOrEqual(0);
  expect(box.x + box.width).toBeLessThanOrEqual(600);
  await page.setViewportSize(view);
  await dialog.getByRole('button', { name: /e2e-link-a/ }).click();
  await expect(page.getByRole('status').filter({ hasText: 'e2e-link-b and e2e-link-a are linked.' })).toBeVisible();
  await expect(dialog).toHaveCount(0);
  await shot(page, 'ax-admin-related-links');

  // The new link shows without a reload, and following it shows the link back.
  await body.getByRole('link', { name: 'e2e-link-a', exact: true }).click();
  await expect(page).toHaveURL(/#\/shared\/rules\/e2e-link-a$/);
  await expect(title).toHaveText('e2e-link-a');
  await expect(body.getByRole('link', { name: 'e2e-link-b', exact: true })).toHaveAttribute('href', '#/shared/rules/e2e-link-b');
  // The server holds both links: they are there after a reload.
  await page.reload();
  await expect(body.getByRole('link', { name: 'e2e-link-b', exact: true })).toBeVisible();
  await expect(body.getByRole('heading', { name: 'Related' })).toBeVisible();

  // What is linked already cannot be picked again.
  await page.getByRole('button', { name: 'Link', exact: true }).click();
  const again = page.getByRole('dialog', { name: 'Link e2e-link-a' });
  await again.getByLabel('Filter rules and skills').fill('e2e-link-b');
  await expect(again.getByRole('button', { name: /e2e-link-b/ })).toBeDisabled();
  await expect(again.getByRole('button', { name: /e2e-link-b/ })).toContainText('linked');
  await page.keyboard.press('Escape');
  await expect(again).toHaveCount(0);

  // A link to a skill opens the Skills page on that skill.
  await body.getByRole('link', { name: skill, exact: true }).click();
  await expect(page).toHaveURL(new RegExp(`#/shared/skills/${skill}$`));
  await expect(title).toHaveText(skill);

  // Novice reads links but cannot add one.
  await page.goto('/#/shared/rules/e2e-link-a');
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('radio', { name: /Novice/ }).click();
  await expect(page.getByRole('button', { name: 'Link', exact: true })).toHaveCount(0);
  await expect(body.getByRole('link', { name: 'e2e-link-b', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('radio', { name: /Hardcore/ }).click();

  // Leave the project as it was.
  for (const id of ['e2e-link-a', 'e2e-link-b']) {
    await page.goto(`/#/shared/rules/${id}`);
    await expect(title).toHaveText(id);
    await page.getByRole('button', { name: 'Delete', exact: true }).click();
    await page.getByRole('dialog', { name: `Delete ${id}?` }).getByRole('button', { name: 'Delete', exact: true }).click();
    await expect(page.getByRole('status').filter({ hasText: `${id} is deleted.` })).toBeVisible();
  }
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

test('agents: an admin makes an agent, sees its IDE file, a hand edit is a conflict, a found file is imported, and both are deleted', async ({ page }) => {
  // docs/specs/agent-orchestration/SPEC-1B.md, D1 and D3 to D5.
  const ide = join(ALPHA_DIR, '.claude', 'agents');
  const policy = join(ALPHA_DIR, '.agents', 'agents');
  mkdirSync(ide, { recursive: true });
  writeFileSync(join(ide, 'e2e-found.md'), '---\nname: e2e-found\ndescription: Found in the IDE folder.\ntools: Read\n---\n\nYou were found.\n');

  await page.goto('/#/shared/agents');
  await expect(page.getByTestId('active-name')).toHaveText('Alpha admin');
  await expect(page.getByRole('heading', { name: 'Agents', level: 1 })).toBeVisible();
  // Agents is in the Policy group, right after Skills.
  const labels = await nav(page).getByRole('link').allTextContents();
  const at = labels.findIndex((label) => label.trim() === 'Skills');
  expect(labels[at + 1]?.trim()).toBe('Agents');

  // Create: the policy file and the IDE file are both written.
  await page.getByRole('button', { name: 'New agent' }).click();
  const create = page.getByRole('dialog', { name: 'New agent' });
  // The structured editor (SPEC-08 U1, U2): one section at a time.
  const section = (dialog: typeof create, title: string) => dialog.getByRole('navigation', { name: 'Sections' }).getByRole('button', { name: title, exact: true }).click();
  await create.getByLabel(/^Name/).fill('e2e-agent');
  await create.getByLabel(/^Description/).fill('Checks things in the browser story.');
  await section(create, 'Permissions');
  await create.getByLabel(/^Allowed tools/).fill('Read, Grep');
  await section(create, 'Instructions');
  await create.getByRole('textbox', { name: /^Instructions/ }).fill('You check things.');
  await create.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText('e2e-agent is saved.')).toBeVisible();
  const agents = page.getByRole('list', { name: 'Agents' });
  const row = agents.getByRole('listitem').filter({ hasText: 'e2e-agent' });
  await expect(row).toBeVisible();
  await expect(page).toHaveURL(/#\/shared\/agents\/e2e-agent$/);
  const detail = page.locator('.page-frame:not([hidden]) .detail-card');
  await expect(detail.locator('.detail-title')).toHaveText('e2e-agent');
  await expect(detail).toContainText('.claude/agents/e2e-agent.md');
  await expect(detail.locator('.detail-body')).toContainText('You check things.');
  expect(readFileSync(join(policy, 'e2e-agent.md'), 'utf8')).toContain('enabled: true');
  expect(readFileSync(join(ide, 'e2e-agent.md'), 'utf8')).toContain('You check things.');
  await shot(page, 'ax-admin-agents');

  // Off asks first (SPEC-07 U3), then removes the IDE file Ax wrote; on writes it again.
  await row.getByRole('switch').click();
  const off = page.getByRole('dialog', { name: 'Switch e2e-agent off?' });
  await expect(off).toContainText('.claude/agents/e2e-agent.md is removed');
  await off.getByRole('button', { name: 'Switch off' }).click();
  await expect(page.getByText('e2e-agent is off.', { exact: false })).toBeVisible();
  expect(existsSync(join(ide, 'e2e-agent.md'))).toBe(false);
  expect(readFileSync(join(policy, 'e2e-agent.md'), 'utf8')).toContain('enabled: false');
  await row.getByRole('switch').click();
  await expect(page.getByText('e2e-agent is on.', { exact: false })).toBeVisible();
  expect(existsSync(join(ide, 'e2e-agent.md'))).toBe(true);

  // A hand edit of the IDE file: the next save says so and leaves the file alone.
  writeFileSync(join(ide, 'e2e-agent.md'), 'edited by hand');
  await detail.getByRole('button', { name: 'Edit' }).click();
  const edit = page.getByRole('dialog', { name: 'Edit e2e-agent' });
  await section(edit, 'Permissions');
  await expect(edit.getByLabel(/^Allowed tools/).locator('xpath=ancestor::*[@data-tag-input][1]')).toHaveAttribute('data-tags', 'Read, Grep');
  await section(edit, 'General');
  await edit.getByLabel(/^Description/).fill('Checks more things.');
  await edit.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText(/e2e-agent is saved, but the IDE file was not changed/)).toBeVisible();
  await expect(row).toContainText('IDE file conflict');
  await expect(detail).toContainText('Ax leaves it alone');
  expect(readFileSync(join(ide, 'e2e-agent.md'), 'utf8')).toBe('edited by hand');
  expect(readFileSync(join(policy, 'e2e-agent.md'), 'utf8')).toContain('Checks more things.');

  // The files Ax does not manage are found, and imported on request.
  mkdirSync(join(ide, 'team'), { recursive: true });
  writeFileSync(join(ide, 'team', 'E2E_Nested.md'), '---\nname: E2E Nested\ndescription: In a subfolder, under a name Ax rewrites.\n---\n\nYou were nested.\n');
  expect(existsSync(join(policy, 'e2e-found.md'))).toBe(false);
  await page.getByRole('button', { name: /^Import agents/ }).click();
  const importing = page.getByRole('dialog', { name: 'Import agents' });
  const found = importing.getByRole('list', { name: 'Agent files: Claude Code, this project' });
  await expect(found.getByRole('listitem').filter({ hasText: 'e2e-found' })).toContainText('Ax manages this file from now on.');
  await expect(found.getByRole('listitem').filter({ hasText: 'e2e-nested' })).toContainText('Moves to .claude/agents/e2e-nested.md');
  await found.getByRole('button', { name: 'Import e2e-found' }).click();
  await expect(page.getByText(/e2e-found is imported/)).toBeVisible();
  await expect(found.getByRole('listitem').filter({ hasText: 'e2e-found' })).toHaveCount(0);
  await importing.getByRole('button', { name: /^Import all/ }).click();
  await expect(page.getByText(/e2e-nested is imported/)).toBeVisible();
  // What is left is the hand-edited file of e2e-agent: its name is taken, so it is not imported with the rest.
  await expect(found.getByRole('listitem')).toHaveCount(1);
  await expect(found.getByRole('listitem')).toContainText('name taken');
  await expect(importing.getByRole('button', { name: 'Replace e2e-agent with .claude/agents/e2e-agent.md' })).toBeVisible();
  await expect(importing.getByRole('button', { name: 'Import all (0)' })).toBeDisabled();
  await importing.getByRole('button', { name: 'Close' }).click();
  await expect(agents.getByRole('listitem').filter({ hasText: 'e2e-found' })).toBeVisible();
  await expect(agents.getByRole('listitem').filter({ hasText: 'e2e-nested' })).toBeVisible();
  expect(existsSync(join(ide, 'team', 'E2E_Nested.md'))).toBe(false);
  expect(readFileSync(join(ide, 'e2e-nested.md'), 'utf8')).toContain('You were nested.');
  expect(readFileSync(join(policy, 'e2e-found.md'), 'utf8')).toContain('You were found.');

  // Delete asks first. The imported agent's IDE file goes with it; the hand-edited one stays.
  for (const name of ['e2e-found', 'e2e-nested', 'e2e-agent']) {
    await agents.getByRole('listitem').filter({ hasText: name }).click();
    await page.locator('.page-frame:not([hidden]) .detail-card').getByRole('button', { name: 'Delete' }).click();
    await page.getByRole('dialog', { name: `Delete ${name}?` }).getByRole('button', { name: 'Delete' }).click();
    // The hand-edited IDE file of e2e-agent stays, and the message says so.
    await expect(page.getByText(new RegExp(`^${name} is deleted`))).toBeVisible();
    await expect(agents.getByRole('listitem').filter({ hasText: name })).toHaveCount(0);
    expect(existsSync(join(policy, `${name}.md`))).toBe(false);
  }
  expect(existsSync(join(ide, 'e2e-found.md'))).toBe(false);
  expect(readFileSync(join(ide, 'e2e-agent.md'), 'utf8')).toBe('edited by hand');
  rmSync(join(ALPHA_DIR, '.claude'), { recursive: true, force: true });
});

test('vault scope: kept memories first, automatic records one click away, each kind with its own icon', async ({ page, request }) => {
  // docs/specs/vault-kind-filters/SPEC.md, B1-B5, C1, D1-D2.
  const headers = { authorization: `Bearer ${ADMIN_KEY}`, accept: 'application/json, text/event-stream' };
  const opened = await request.post(ALPHA, {
    headers,
    data: { jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocolVersion: '2025-11-25', capabilities: {}, clientInfo: { name: 'e2e', version: '1' } } },
  });
  const session = opened.headers()['mcp-session-id'] ?? '';
  let nextId = 2;
  const call = async (name: string, args: Record<string, unknown>): Promise<Record<string, unknown>> => {
    const answer = await request.post(ALPHA, {
      headers: { ...headers, 'mcp-session-id': session, 'mcp-protocol-version': '2025-11-25' },
      data: { jsonrpc: '2.0', id: nextId++, method: 'tools/call', params: { name, arguments: args } },
    });
    const body = await answer.json() as { result: { isError?: boolean; structuredContent?: Record<string, unknown> } };
    expect(body.result.isError ?? false, `${name} ${JSON.stringify(args)}`).toBe(false);
    return body.result.structuredContent ?? {};
  };
  const idOf = async (title: string): Promise<string> => {
    const listed = await call('ax_memory_manage', { action: 'list', text: title });
    const found = (listed.memories as { id: string; title: string }[]).find((m) => m.title === title);
    expect(found, title).toBeTruthy();
    return found!.id;
  };
  // One kept decision, and one record of an automatic kind (a memory moved to `doc`).
  await call('ax_remember', { title: 'E2E scope decision', body: 'Line one.\nLine two of the decision.', kind: 'decision' });
  await call('ax_remember', { title: 'E2E scope record', body: 'A page ax indexed by itself.', kind: 'note' });
  const decisionId = await idOf('E2E scope decision');
  const recordId = await idOf('E2E scope record');
  await call('ax_memory_manage', { action: 'update', id: recordId, kind: 'doc' });

  await page.goto('/#/memory/vault');
  const frame = page.locator('.page-frame:not([hidden])');
  const memories = frame.getByRole('listbox', { name: 'Memories' });
  const scope = frame.getByRole('radiogroup', { name: 'Scope' });
  const kind = frame.getByRole('combobox', { name: 'Kind' });

  // B1: the page opens on Kept; the automatic record is not in the list.
  await expect(scope.getByRole('radio', { name: 'Kept' })).toHaveAttribute('aria-checked', 'true');
  const decision = memories.getByRole('option').filter({ hasText: 'E2E scope decision' });
  await expect(decision).toBeVisible();
  await expect(memories.getByRole('option').filter({ hasText: 'E2E scope record' })).toHaveCount(0);
  await expect(frame.locator('.stat-label')).toHaveText('kept');
  // C1, D1, D2: the icon and label of the kind, one line of text, and no confidence bar.
  await expect(decision.getByRole('img', { name: 'Decision' }).locator('.codicon-milestone')).toBeVisible();
  await expect(decision.locator('.policy-row-sub')).toHaveText('Decision · Line one. Line two of the decision.');
  await expect(decision.locator('.confidence')).toHaveCount(0);
  // B3: the menu lists the kinds that exist, with their counts, and not the automatic one.
  await expect(kind.locator('option', { hasText: /^Decision \(\d[\d,]*\)$/ })).toHaveCount(1);
  await expect(kind.locator('option', { hasText: /^Document/ })).toHaveCount(0);
  await shot(page, 'ax-admin-vault-kept');

  // B4: a kind chosen under Kept does not survive the switch to Automatic.
  await kind.selectOption('decision');
  await expect(frame.locator('.stat-label')).toHaveText('matching');
  await scope.getByRole('radio', { name: 'Automatic' }).click();
  await expect(kind).toHaveValue('all');
  const record = memories.getByRole('option').filter({ hasText: 'E2E scope record' });
  await expect(record).toBeVisible();
  await expect(record.getByRole('img', { name: 'Document' }).locator('.codicon-book')).toBeVisible();
  await expect(memories.getByRole('option').filter({ hasText: 'E2E scope decision' })).toHaveCount(0);
  await expect(kind.locator('option', { hasText: /^Document \(\d[\d,]*\)$/ })).toHaveCount(1);
  await expect(kind.locator('option', { hasText: /^Decision/ })).toHaveCount(0);

  // Everything shows both; the choice survives a reload (B2 keeps the stored filter).
  await scope.getByRole('radio', { name: 'Everything' }).click();
  await expect(decision).toBeVisible();
  await expect(record).toBeVisible();
  await page.reload();
  await expect(frame.getByRole('radiogroup', { name: 'Scope' }).getByRole('radio', { name: 'Everything' })).toHaveAttribute('aria-checked', 'true');

  // Leave the vault as the other tests expect it: default filter, test rows gone.
  await frame.getByRole('radiogroup', { name: 'Scope' }).getByRole('radio', { name: 'Kept' }).click();
  await call('ax_memory_manage', { action: 'forget', id: decisionId });
  await call('ax_memory_manage', { action: 'forget', id: recordId });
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

test('accent: the color is chosen under This browser, colors the dot grid, and stays after a reload', async ({ page }) => {
  // docs/specs/admin-accent-color/SPEC.md, scenarios A1-A3, A7, A8.
  const root = page.locator('html');
  const accent = () => page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue('--accent').trim());
  const stored = () => page.evaluate(() => window.localStorage.getItem('ax-admin:accent'));
  // Whatever leaves the browser while the accent changes must not carry the choice.
  const sent: string[] = [];
  page.on('request', (request) => { sent.push(`${request.url()} ${request.postData() ?? ''}`); });
  // The most opaque pixel of the backdrop: the middle of a dot, in the dot color.
  const dot = () => page.evaluate(() => {
    const canvas = document.querySelector<HTMLCanvasElement>('.admin-backdrop-canvas');
    const data = canvas?.getContext('2d')?.getImageData(0, 0, canvas.width, canvas.height).data;
    if (!data) throw new Error('no backdrop');
    let best = 0;
    for (let i = 0; i < data.length; i += 4) if ((data[i + 3] ?? 0) > (data[best + 3] ?? 0)) best = i;
    if ((data[best + 3] ?? 0) === 0) throw new Error('the backdrop is empty');
    return { r: data[best] ?? 0, g: data[best + 1] ?? 0, b: data[best + 2] ?? 0 };
  });

  // A1: nothing stored is lime, exactly as before.
  await page.goto('/');
  expect(await stored()).toBeNull();
  await expect(root).toHaveAttribute('data-accent', 'lime');
  expect(await accent()).toBe('#b9ff6a');
  const lime = await dot();
  expect(lime.g - lime.b).toBeGreaterThan(60);

  await nav(page).getByRole('link', { name: 'Settings', exact: true }).click();
  await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'This browser' }).click();
  const picker = page.getByRole('region', { name: 'This browser' }).getByRole('radiogroup', { name: 'Accent color' });
  await expect(picker.getByRole('radio')).toHaveCount(7);
  await expect(picker.getByRole('radio', { checked: true })).toHaveAccessibleName('Lime');

  // A2: picking colors the page at once and stores the id in the browser only.
  await picker.getByRole('radio', { name: 'VS Code blue' }).click();
  await expect(root).toHaveAttribute('data-accent', 'vscode');
  await expect(picker.getByRole('radio', { checked: true })).toHaveCount(1);
  await expect(picker.getByRole('radio', { checked: true })).toHaveAccessibleName('VS Code blue');
  expect(await accent()).toBe('#4daafc');
  expect(await stored()).toBe('vscode');
  // N3: a state color keeps its value.
  expect(await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue('--ok').trim())).toBe('#7ee2a8');
  // A7: the dot grid follows without a reload.
  await expect.poll(async () => { const c = await dot(); return c.b - c.g; }).toBeGreaterThan(60);
  await shot(page, 'settings-accent');

  // A3: the choice is there after a reload, before anything is clicked.
  await page.reload();
  await expect(root).toHaveAttribute('data-accent', 'vscode');
  expect(await accent()).toBe('#4daafc');
  await expect.poll(async () => { const c = await dot(); return c.b - c.g; }).toBeGreaterThan(60);

  // A8: the gear dialog has the same picker, and the palette switches too.
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  const dialog = page.getByRole('dialog').getByRole('radiogroup', { name: 'Accent color' });
  await expect(dialog.getByRole('radio', { checked: true })).toHaveAccessibleName('VS Code blue');
  await dialog.getByRole('radio', { name: 'Sand' }).click();
  await expect(root).toHaveAttribute('data-accent', 'sand');
  await page.keyboard.press('Escape');
  await page.keyboard.press('ControlOrMeta+k');
  await page.keyboard.type('Accent: ');
  await expect(page.getByRole('option', { name: /Accent: Sand/ })).toHaveCount(0);
  await page.getByRole('option', { name: /Accent: Lime/ }).click();
  await expect(root).toHaveAttribute('data-accent', 'lime');
  expect(await accent()).toBe('#b9ff6a');
  expect(await stored()).toBe('lime');
  expect(sent.length).toBeGreaterThan(0);
  expect(sent.filter((request) => /accent|vscode|sand/i.test(request))).toEqual([]);
});

test('focus lap: a light laps the border of every text box on every page, once per focus', async ({ page }) => {
  // docs/specs/admin-focus-lap/SPEC.md, scenarios F1-F8.
  const routes = ['/overview', '/shared/rules', '/shared/skills', '/shared/agents', '/policy/specs', '/shared/capture', '/code/search', '/code/symbol', '/code/explore', '/code/architecture', '/code/files', '/memory/vault', '/memory/notes', '/history', '/memory/sessions', '/activity/logs', '/activity/stats', '/activity/usage', '/system/operations', '/system/settings', '/tools'];
  // These pages have a text box for certain; the sweep waits for it, so a page that is still loading does not pass empty.
  const withBoxes = ['/overview', '/shared/rules', '/shared/agents', '/shared/capture', '/code/search', '/code/symbol', '/code/explore', '/memory/vault', '/activity/logs', '/system/settings'];
  // F3: every text box on every page.
  const perPage: Record<string, number> = {};
  for (const route of routes) {
    await page.goto(`/#${route}`);
    await expect(page).toHaveURL(new RegExp(`#${route}$`));
    await page.waitForLoadState('networkidle');
    if (withBoxes.includes(route)) await expect(visible(page).locator(TYPING).first()).toBeVisible();
    const { checked, wrong } = await sweepLaps(page);
    expect(wrong, route).toEqual([]);
    perPage[route] = checked;
  }
  // The sweep found the boxes it is there for; a page without any would prove nothing.
  for (const route of withBoxes) {
    expect(perPage[route], route).toBeGreaterThan(0);
  }

  // F3: the dialogs. The connection form, and the palette (F2: the lap is on the field around the input).
  await page.getByRole('button', { name: 'Connections', exact: true }).click();
  await connections(page).getByRole('button', { name: 'Add connection' }).click();
  await expect(page.getByLabel('Address')).toBeFocused();
  const form = await sweepLaps(page);
  expect(form.wrong).toEqual([]);
  expect(form.checked).toBeGreaterThanOrEqual(3);
  // The sweep left no field focused; a reload closes the panel whatever has the focus.
  await page.goto('/#/code/search');
  await page.reload();
  await expect(connections(page)).toHaveCount(0);
  // Ctrl+K is heard once the shell is up; before that the key goes nowhere. The navigation is on
  // screen a moment before the shell listens to keys, and on a fast Linux runner the key fell in
  // between. The footer names the access level once the environment has answered, which is later.
  await expect(nav(page)).toBeVisible();
  await expect(page.getByTestId('access-level')).toBeVisible();
  await page.keyboard.press('ControlOrMeta+k');
  await expect(page.getByRole('dialog', { name: 'Command palette' })).toBeVisible();
  const palette = await sweepLaps(page);
  expect(palette.wrong).toEqual([]);
  expect(palette.checked).toBeGreaterThan(0);
  await page.reload();
  await expect(page.getByRole('dialog', { name: 'Command palette' })).toHaveCount(0);

  // F1, F8, N2: a plain text box. Nothing moves, and the lap ends in the usual focus look.
  await page.goto('/#/system/settings');
  await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Ship' }).click();
  const plain = visible(page).locator('input.stg-input').first();
  await expect(plain).toBeVisible();
  const box = () => plain.evaluate((el) => { const r = el.getBoundingClientRect(); return [r.x, r.y, r.width, r.height, getComputedStyle(el).borderTopWidth].join(' '); });
  // The Ship section finishes loading after its first field shows, and a line above it can still
  // arrive; measure once the page is quiet and the box has stopped moving.
  await page.waitForLoadState('networkidle');
  // The click on Ship can leave the page scrolled with this field half above the edge. A browser
  // scrolls a field it focuses into view, and here it does so smoothly, so the field would move
  // after the focus for a reason that has nothing to do with the lap. Measure it in full view.
  await plain.evaluate((el) => el.scrollIntoView({ block: 'center', behavior: 'instant' }));
  let settled = await box();
  await expect.poll(async () => { const now = await box(); const same = now === settled; settled = now; return same; }).toBe(true);
  const before = settled;
  await plain.focus();
  expect(await lapsAtFocus(page)).toBe(1);
  expect(await plain.evaluate((el, lap) => el.getAnimations().filter((a) => a instanceof CSSAnimation && a.animationName === lap).map((a) => `${a.effect?.getComputedTiming().duration} ${a.effect?.getComputedTiming().iterations}`), LAP)).toEqual(['900 1']);
  expect(await box()).toBe(before);
  // F1: the field's own border steps aside, or it would cover the light.
  expect(await plain.evaluate((el) => getComputedStyle(el).borderTopColor)).toBe('rgba(0, 0, 0, 0)');
  // F6: the light is the accent color.
  expect(await plain.evaluate((el) => getComputedStyle(el).backgroundImage)).toContain('conic-gradient');
  // The head of the light is the accent mixed into the quiet field line (styles/shell.css), so the
  // gradient holds that mix, resolved by the browser, and not the bare accent.
  const lapHead = () => page.evaluate(() => {
    const probe = document.createElement('span');
    probe.style.color = 'color-mix(in srgb, var(--accent) 55%, var(--field-line))';
    document.body.append(probe);
    const color = getComputedStyle(probe).color;
    probe.remove();
    return color;
  });
  const head = await lapHead();
  expect(await plain.evaluate((el) => getComputedStyle(el).backgroundImage)).toContain(head);
  // F4: it ends by itself, and the field looks focused as before.
  await expect.poll(() => lapsAtFocus(page)).toBe(0);
  await expect(plain).toBeFocused();
  expect(await box()).toBe(before);
  expect(await plain.evaluate((el) => `${getComputedStyle(el).backgroundImage} ${getComputedStyle(el).borderTopColor}`)).toBe('none rgb(185, 255, 106)');
  // F4: leaving and coming back plays it again.
  await plain.blur();
  expect(await lapsAtFocus(page)).toBe(0);
  await plain.focus();
  expect(await lapsAtFocus(page)).toBe(1);
  await plain.blur();

  // F6: another accent, another light.
  await page.evaluate(() => document.documentElement.setAttribute('data-accent', 'vscode'));
  await plain.focus();
  const otherHead = await lapHead();
  expect(otherHead).not.toBe(head);
  expect(await plain.evaluate((el) => getComputedStyle(el).backgroundImage)).toContain(otherHead);
  await plain.blur();
  await page.evaluate(() => document.documentElement.setAttribute('data-accent', 'lime'));

  // F5: other controls get no lap.
  await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Reviews' }).click();
  const select = page.getByRole('combobox', { name: 'Review comment language', exact: true });
  await select.focus();
  await expect(select).toBeFocused();
  expect(await lapsAtFocus(page)).toBe(0);
  const button = page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Ship' });
  await button.focus();
  await expect(button).toBeFocused();
  expect(await lapsAtFocus(page)).toBe(0);
  for (const kind of ['[role="switch"]', 'input[type="checkbox"]', 'input[type="radio"]']) {
    const control = page.locator(kind).locator('visible=true').first();
    if (await control.count() === 0) continue;
    await control.focus();
    expect(await lapsAtFocus(page), kind).toBe(0);
  }

  // F7: with reduced motion the focus look is there at once, without a lap.
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Ship' }).click();
  await plain.focus();
  await expect(plain).toBeFocused();
  expect(await lapsAtFocus(page)).toBe(0);
  expect(await plain.evaluate((el) => getComputedStyle(el).borderTopColor)).toBe('rgb(185, 255, 106)');
  await plain.blur();
  expect((await sweepLaps(page)).wrong.every((line) => line.endsWith(': no lap'))).toBe(true);
  await page.emulateMedia({ reducedMotion: 'no-preference' });
});

test('leaving a page before its list loads keeps the new address', async ({ page }) => {
  // evidence/12/browser-pass.md D1; admin-multiselect F2 and F7. A change of page is applied in a view
  // transition; while it runs, the page the user left is still the rendered one. Its list finishing
  // then must not open its first row over the new address. The transition is slowed down here, and
  // the Rules list held until the user has left, so that moment is certain instead of a race.
  // Every address the page takes is recorded: the Skills page opening its own first row afterwards
  // would hide a Rules address that was there in between.
  await page.addInitScript(() => {
    Object.defineProperty(Document.prototype, 'startViewTransition', {
      configurable: true,
      value: (update: () => void) => {
        const done = new Promise<void>((resolve) => setTimeout(() => { update(); resolve(); }, 1000));
        return { finished: done, ready: done, updateCallbackDone: done, skipTransition() {} };
      },
    });
    const seen: string[] = [];
    (window as unknown as { axAddresses: string[] }).axAddresses = seen;
    const replaceState = history.replaceState.bind(history);
    history.replaceState = (data, unused, url) => {
      replaceState(data, unused, url);
      seen.push(window.location.hash);
    };
    window.addEventListener('hashchange', () => seen.push(window.location.hash));
  });
  const addresses = () => page.evaluate(() => (window as unknown as { axAddresses: string[] }).axAddresses.slice());
  let release = () => {};
  const gate = new Promise<void>((resolve) => { release = resolve; });
  let held = () => {};
  const asked = new Promise<void>((resolve) => { held = resolve; });
  await page.route('**/remote/tools/ax_rules', async (route) => {
    held();
    await gate;
    await route.continue();
  });
  await page.goto('/#/overview');
  await expect(visible(page).getByRole('heading', { level: 1 })).toBeVisible();

  await page.evaluate(() => { window.location.hash = '#/shared/rules'; });
  await asked;
  await expect(visible(page).getByRole('heading', { level: 1, name: 'Rules' })).toBeVisible();
  await expect(visible(page).getByRole('listbox', { name: 'Rules' })).toHaveCount(0);

  // The user leaves for Skills; the Rules list answers while the change of page is still running.
  const before = (await addresses()).length;
  await page.evaluate(() => { window.location.hash = '#/shared/skills'; });
  const answered = page.waitForResponse('**/remote/tools/ax_rules');
  release();
  await answered;
  await page.waitForTimeout(200);
  // Still inside the transition: the address is the one the user chose.
  expect(page.url()).toMatch(/#\/shared\/skills$/);
  await expect(visible(page).getByRole('heading', { level: 1, name: 'Skills' })).toBeVisible();
  // Skills opens its own first row.
  await expect(visible(page).getByRole('listbox', { name: 'Skills' }).getByRole('option', { selected: true })).toBeVisible();
  await expect(page).toHaveURL(/#\/shared\/skills\/[^/]+$/);
  await page.waitForTimeout(500);
  await expect(page).toHaveURL(/#\/shared\/skills\/[^/]+$/);
  // At no moment after leaving did the address name Rules.
  const after = (await addresses()).slice(before);
  expect(after.length).toBeGreaterThan(0);
  expect(after.filter((hash) => !hash.startsWith('#/shared/skills'))).toEqual([]);
  await page.unroute('**/remote/tools/ax_rules');
});

// docs/specs/architecture-restore: the Map view is the Command Center Graph page,
// restored. These steps are the original graph e2e specs (graph-obsidian,
// graph-selection-idle) on the real index of the alpha project, no mock data.
const graphWrap = (page: Page) => visible(page).locator('.graph-canvas-wrap');
async function settledGraphNodes(page: Page) {
  const wrap = graphWrap(page);
  await expect(wrap).toHaveAttribute('data-settled', 'true', { timeout: 30_000 });
  return wrap.evaluate((el) => {
    const probe = el as HTMLElement & { axGraphNodes?: () => { key: string; x: number; y: number }[] };
    const canvas = el.querySelector('canvas');
    return (probe.axGraphNodes?.() ?? []).filter((n) => document.elementFromPoint(n.x, n.y) === canvas);
  });
}

test('architecture map R1-R9: the restored graph streams, lays out, hovers, selects, filters and exports', async ({ page }) => {
  test.setTimeout(120_000);
  await page.addInitScript(() => {
    const w = window as Window & { axClears?: number };
    w.axClears = 0;
    const clear = CanvasRenderingContext2D.prototype.clearRect;
    CanvasRenderingContext2D.prototype.clearRect = function (...args: Parameters<typeof clear>) {
      // Only the map's canvas: the admin's animated grid backdrop clears its own.
      if (this.canvas.classList.contains('graph-canvas')) w.axClears = (w.axClears ?? 0) + 1;
      return clear.apply(this, args);
    };
  });
  await page.goto('/#/code/architecture');
  const view = visible(page);
  // R1: Map is the first view, and Insights and Report stay available.
  await expect(view.getByRole('radio', { name: 'Map' })).toBeChecked();
  await expect(view.getByRole('radio', { name: 'Insights' })).toBeVisible();
  await expect(view.getByRole('radio', { name: 'Report' })).toBeVisible();
  // R2: the original toolbar, legend and canvas tools.
  await expect(view.getByRole('tab', { name: 'Structure' })).toHaveAttribute('aria-selected', 'true');
  await expect(view.getByRole('tab', { name: 'Domain' })).toBeVisible();
  await expect(view.locator('.graph-meta').first()).toHaveText(/\d+ of \d+ nodes · \d+ edges/, { timeout: 30_000 });
  await expect(view.locator('.graph-density-value').first()).toHaveText('100 nodes');
  // The redesign: a communities rail named after folders, and a page that never scrolls.
  const rail = view.getByRole('complementary', { name: 'Communities and hubs' });
  await expect(rail.locator('.graph-rail-title').first()).toHaveText('Communities');
  await expect(rail.locator('.graph-rail-row').first()).toBeVisible();
  await rail.locator('summary', { hasText: 'Key' }).click();
  for (const kind of ['extracted', 'inferred', 'ambiguous']) await expect(rail).toContainText(kind);
  await rail.locator('summary', { hasText: 'Key' }).click();
  expect(await page.evaluate(() => { const c = document.querySelector('.content')!; return c.scrollHeight - c.clientHeight; })).toBeLessThanOrEqual(1);
  // R3: the force layout comes to rest with nodes on the canvas.
  const found = await settledGraphNodes(page);
  expect(found.length).toBeGreaterThan(0);
  await shot(page, 'architecture-map');

  // R4: hover marks the node and lights up its neighbourhood.
  const node = found[0]!;
  await page.mouse.move(node.x, node.y);
  await expect(graphWrap(page)).toHaveAttribute('data-hover', node.key);
  // R5: a click opens the detail blade with callers and callees; Show selection appears.
  await page.mouse.down();
  await page.mouse.up();
  const blade = page.getByRole('complementary', { name: node.key });
  await expect(blade).toBeVisible();
  await expect(blade).toContainText('Callers');
  await expect(blade).toContainText('Callees');
  await expect(view.getByRole('button', { name: /Show selection/ })).toBeVisible();
  await shot(page, 'architecture-map-selected');
  // R6: the selection keeps moving while it lasts (08dced40), capped at about
  // 30 frames a second; once it is closed the canvas stops redrawing.
  const clears = () => page.evaluate(() => (window as Window & { axClears?: number }).axClears ?? 0);
  await page.mouse.move(5, 5);
  await page.waitForTimeout(1000);
  const selectedFrom = await clears();
  await page.waitForTimeout(1000);
  expect(await clears() - selectedFrom).toBeLessThanOrEqual(35);
  await blade.getByRole('button', { name: 'Close' }).click();
  await expect(blade).toBeHidden();
  await page.waitForTimeout(1000);
  const closedFrom = await clears();
  await page.waitForTimeout(1000);
  expect(await clears() - closedFrom).toBeLessThan(5);

  // R7: the Obsidian-style settings panel with its defaults; an outside click closes it.
  await view.getByRole('button', { name: 'Graph settings' }).click();
  const settings = page.getByRole('dialog', { name: 'Graph settings' });
  await expect(settings).toBeVisible();
  for (const title of ['Filters', 'Groups', 'Display', 'Forces']) await expect(settings.getByRole('button', { name: title, exact: false }).first()).toBeVisible();
  await expect(settings.getByLabel('Repel force')).toHaveValue('10');
  await expect(settings.getByLabel('Link distance')).toHaveValue('250');
  // Outside the dialog but never on a node: a canvas corner can hold one,
  // and selecting it would open a detail blade over the controls below.
  await rail.locator('.graph-rail-hint').click();
  await expect(settings).toHaveCount(0);

  // R8: a community in the rail filters the canvas; the rail can be hidden and shown.
  const railRow = rail.locator('.graph-rail-row').first();
  await railRow.click();
  await expect(railRow).toHaveAttribute('aria-pressed', 'true');
  await expect(view.locator('.graph-meta').filter({ hasText: /match/ })).toBeVisible();
  await railRow.click();
  await expect(railRow).toHaveAttribute('aria-pressed', 'false');
  // A one-node community selects its node, and the detail blade then covers
  // the map's buttons: close it first.
  const bladeClose = view.locator('.detail-close');
  if (await bladeClose.count()) await bladeClose.first().click();
  await view.getByRole('button', { name: 'Hide panel' }).click();
  await expect(rail).toHaveCount(0);
  await view.getByRole('button', { name: 'Communities' }).click();
  await expect(rail).toBeVisible();

  // R9: export downloads the density slice from the environment.
  await view.locator('.graph-more > summary').click();
  const download = page.waitForEvent('download');
  await view.getByRole('button', { name: 'Download' }).click();
  expect((await download).suggestedFilename()).toBe('graph.json');
  await expect(view.locator('.graph-export-summary')).toHaveText(/\d+ nodes · \d+ edges · density limit 100/);

  // R10: the domain view needs no agent: without a saved map with flows, ax
  // builds one from the call graph. `ax init` seeds a responsibility model whose
  // `symbol references symbol` edge the validator rejects; that file is skipped
  // with a note instead of leaving the view empty.
  await view.getByRole('tab', { name: 'Domain' }).click();
  await expect(view.locator('.graph-legend-title').first()).toHaveText('Domain kinds');
  await expect(view.locator('.graph-domain-source, .graph-overlay').first()).toContainText(/Built by ax|No entry points found/);
  await view.getByRole('tab', { name: 'Structure' }).click();
  await settledGraphNodes(page);

  // R11: visual regression of the settled map, against the recorded baseline.
  await expect(view.locator('.arch-graph')).toHaveScreenshot('architecture-map.png', { maxDiffPixelRatio: 0.02, animations: 'disabled' });

  // R12: Insights keeps the newer lists, without a second graph canvas.
  await view.getByRole('radio', { name: 'Insights' }).click();
  await expect(view.getByRole('heading', { name: 'Most connected' })).toBeVisible();
  await expect(view.getByRole('heading', { name: 'Surprising links' })).toBeVisible();
  await expect(view.locator('canvas')).toHaveCount(0);
  await view.getByRole('radio', { name: 'Map' }).click();
});

test('access: an admin adds a member and a client, sees a new token once, and takes it all back', async ({ page }) => {
  // docs/specs/remote-admin-access/SPEC.md, slice A.
  await page.goto('/#/system/settings');
  const sections = page.getByRole('navigation', { name: 'Settings sections' });
  await sections.getByRole('button', { name: 'Users & roles' }).click();
  const team = page.getByRole('region', { name: 'Users & roles' });
  await expect(team).toContainText('whole machine behind Alpha admin');

  // The form says what is missing. The admin grant has an owner's rights and may hand out ownership
  // (docs/specs/remote-admin-settings-rest/SPEC-N.md, N1).
  await team.getByRole('button', { name: 'Add member' }).click();
  const add = page.getByRole('dialog', { name: 'Add member' });
  await add.getByRole('button', { name: 'Add member' }).click();
  await expect(add.getByRole('alert')).toHaveText('Enter a name.');
  await add.getByLabel('Name').fill('Eve Example');
  await expect(add.getByRole('checkbox', { name: 'Owner' })).toBeEnabled();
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
  // docs/specs/remote-admin-access/SPEC-C.md and docs/specs/headless-replication/SPEC.md.
  // A build without the `replication` feature shows the trusted nodes only.
  const full = process.env.AX_E2E_REPLICATION === '1';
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

test('slice D: the dashboard port, the found repositories, the server facts, an IDE entry and the light theme', async ({ page }) => {
  // docs/specs/remote-admin-settings-rest/SPEC-D.md.
  const shipFile = join(ALPHA_DIR, '.ax', 'ship.toml');
  const stored = () => readFileSync(shipFile, 'utf8');
  const freePort = () => new Promise<number>((resolve, reject) => {
    const probe = createServer();
    probe.once('error', reject);
    probe.listen(0, '127.0.0.1', () => {
      const { port } = probe.address() as AddressInfo;
      probe.close(() => resolve(port));
    });
  });
  // A stand-in for a running dashboard: a program that listens on the saved port.
  const center = createServer();
  await new Promise<void>((resolve) => { center.listen(0, '127.0.0.1', resolve); });
  const current = (center.address() as AddressInfo).port;
  const next = await freePort();
  expect(stored()).toMatch(/web_port = \d+/);
  writeFileSync(shipFile, stored().replace(/web_port = \d+/, `web_port = ${current}`).replace(/git_roots = \[[^\]]*\]/, 'git_roots = ["api", "web"]'));

  try {
    await page.goto('/#/system/settings');
    const sections = page.getByRole('navigation', { name: 'Settings sections' });
    const bar = page.getByRole('region', { name: 'Unsaved changes' });
    // A headless Ax keeps the dashboard port and the repositories under Ship.
    await sections.getByRole('button', { name: 'Ship' }).click();

    // D2: the found repositories are shown and cannot be edited.
    const roots = page.locator('[data-setting="ship.git_roots"]');
    await expect(roots.getByRole('textbox')).toHaveValue('api\nweb');
    await expect(roots.getByRole('textbox')).toHaveAttribute('readonly', '');
    await expect(roots).toContainText('read-only');
    await expect(roots.getByRole('button')).toHaveCount(0);

    // D2: the port is not changed while a program listens on the current one.
    const port = page.getByRole('spinbutton', { name: 'Dashboard port' });
    await expect(port).toHaveValue(String(current));
    // A port is not counted in tokens.
    await expect(page.locator('[data-setting="ship.web_port"]')).not.toContainText('tokens');
    await port.fill('0');
    await bar.getByRole('button', { name: 'Save changes' }).click();
    await expect(page.locator('[data-setting="ship.web_port"]').getByRole('alert')).toHaveText(/Enter a number from 1 to 65535/);
    await port.fill(String(next));
    await bar.getByRole('button', { name: 'Save changes' }).click();
    await expect(page.locator('[data-setting="ship.web_port"]').getByRole('alert')).toHaveText(/Cannot change while a program listens on the current port/);
    await expect(bar).toContainText('Nothing was saved.');
    expect(stored()).toContain(`web_port = ${current}`);

    // With that program stopped the same change is saved.
    await new Promise<void>((resolve) => { center.close(() => resolve()); });
    await bar.getByRole('button', { name: 'Save changes' }).click();
    await expect(bar).toHaveCount(0);
    await expect(port).toHaveValue(String(next));
    expect(stored()).toContain(`web_port = ${next}`);
    // The save kept the repositories it was not asked to change.
    expect(stored()).toMatch(/git_roots = \[\s*"api",\s*"web",?\s*\]/);

    // D4: what the server says about itself, and no secret.
    await sections.getByRole('button', { name: 'Status' }).click();
    const facts = page.getByTestId('server-facts');
    await expect(facts).toContainText('https://ax.example.test');
    await expect(facts).toContainText('https://ax.example.test/projects/alpha/mcp');
    await expect(facts).toContainText('Built-in sign-in of this server');
    await expect(facts).toContainText(process.env.AX_E2E_REPLICATION === '1' ? 'Can run on this server' : 'Not available on this server');
    await expect(page.getByRole('region', { name: 'Status' })).not.toContainText(ADMIN_KEY);

    // D3: the entry for an IDE names the project address and nothing secret.
    await sections.getByRole('button', { name: 'Connect an IDE' }).click();
    await expect(page.getByTestId('project-address')).toContainText('https://ax.example.test/projects/alpha/mcp');
    const entries: Record<string, unknown> = {};
    for (const client of ['cursor', 'vscode', 'claude-code', 'proxy']) {
      entries[client] = JSON.parse((await page.locator(`[data-client="${client}"] pre`).textContent()) ?? '');
    }
    // The entries are shown in colour: keys and strings each in their own.
    await expect(page.locator('[data-client="cursor"] pre .hljs-attr').first()).toHaveText('"mcpServers"');
    await expect(page.locator('[data-client="cursor"] pre .hljs-string').first()).toHaveText('"https://ax.example.test/projects/alpha/mcp"');
    expect(entries.cursor).toEqual({ mcpServers: { 'ax-alpha': { url: 'https://ax.example.test/projects/alpha/mcp' } } });
    expect(entries.vscode).toEqual({ servers: { 'ax-alpha': { type: 'http', url: 'https://ax.example.test/projects/alpha/mcp' } } });
    expect(entries['claude-code']).toEqual({ mcpServers: { 'ax-alpha': { type: 'http', url: 'https://ax.example.test/projects/alpha/mcp' } } });
    expect(entries.proxy).toEqual({ mcpServers: { 'ax-alpha': { command: 'ax', args: ['mcp', 'remote', 'proxy', '--url', 'https://ax.example.test/projects/alpha/mcp'] } } });
    expect(JSON.stringify(entries)).not.toContain(ADMIN_KEY);

    // D1: the light theme recolors the page, stays after a reload, and never leaves the browser.
    const sent: string[] = [];
    page.on('request', (request) => { sent.push(`${request.url()} ${request.postData() ?? ''}`); });
    const root = page.locator('html');
    const token = (name: string) => page.evaluate((n) => getComputedStyle(document.documentElement).getPropertyValue(n).trim(), name);
    const ground = () => page.evaluate(() => getComputedStyle(document.body).backgroundColor);
    await sections.getByRole('button', { name: 'This browser' }).click();
    const themes = page.getByRole('radiogroup', { name: 'Theme' });
    await expect(themes.getByRole('radio', { name: /^Dark/ })).toHaveAttribute('aria-checked', 'true');
    await expect(root).toHaveAttribute('data-theme', 'dark');
    expect(await token('--bg')).toBe('#080a09');
    const darkAccent = await token('--accent');
    await themes.getByRole('radio', { name: /^Light/ }).click();
    await expect(root).toHaveAttribute('data-theme', 'light');
    await expect(themes.getByRole('radio', { name: /^Light/ })).toHaveAttribute('aria-checked', 'true');
    expect(await token('--bg')).toBe('#f4f6f2');
    expect(await ground()).toBe('rgb(244, 246, 242)');
    expect(await token('--text')).toBe('#2b332c');
    expect(await token('--accent')).not.toBe(darkAccent);
    expect(await page.evaluate(() => window.localStorage.getItem('ax-admin:theme'))).toBe('light');
    await page.reload();
    await expect(root).toHaveAttribute('data-theme', 'light');
    expect(await ground()).toBe('rgb(244, 246, 242)');
    await expect(page.getByRole('heading', { name: 'Settings', level: 1 })).toBeVisible();
    expect(sent.filter((line) => /ax-admin:theme|"theme"|data-theme/.test(line))).toEqual([]);

    // Back to dark: every token is the one it was.
    await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'This browser' }).click();
    await page.getByRole('radiogroup', { name: 'Theme' }).getByRole('radio', { name: /^Dark/ }).click();
    await expect(root).toHaveAttribute('data-theme', 'dark');
    expect(await token('--bg')).toBe('#080a09');
    expect(await token('--accent')).toBe(darkAccent);
    expect(await ground()).toBe('rgb(8, 10, 9)');
  } finally {
    if (center.listening) center.close();
  }
});

test('slice E: policy settings, a knowledge export with its check, and the neural status', async ({ page }) => {
  // docs/specs/remote-admin-settings-rest/SPEC-E.md.
  const axJson = () => JSON.parse(readFileSync(join(ALPHA_DIR, 'ax.json'), 'utf8'));
  const bundle = join(ALPHA_DIR, '.ax', 'knowledge', 'index.md');
  await page.goto('/#/system/settings');
  const sections = page.getByRole('navigation', { name: 'Settings sections' });
  const bar = page.getByRole('region', { name: 'Unsaved changes' });

  // E1: two policy settings are saved with one request, where the policy engine reads them.
  await sections.getByRole('button', { name: 'Policy', exact: true }).click();
  const review = page.getByRole('switch', { name: 'Review required' });
  const storage = page.getByRole('combobox', { name: 'Default storage' });
  await expect(review).toHaveAttribute('aria-checked', 'false');
  await expect(storage).toHaveValue('files');
  await review.click();
  await storage.selectOption('database');
  await expect(bar).toContainText('2 unsaved changes');
  await bar.getByRole('button', { name: 'Save changes' }).click();
  await expect(bar).toHaveCount(0);
  expect(axJson().policy.requireReview).toBe(true);
  expect(axJson().policy.storage).toBe('database');
  // L2: renaming the rules folder asks first, then moves it on the server.
  const folder = page.getByRole('textbox', { name: 'Rules folder' });
  const move = page.getByRole('dialog', { name: 'Move the rules folder of Alpha admin?' });
  await expect(folder).toHaveValue('.agents');
  expect(existsSync(join(ALPHA_DIR, '.agents'))).toBe(true);
  await folder.fill('.ax');
  await bar.getByRole('button', { name: 'Save changes' }).click();
  await move.getByRole('button', { name: 'Save and move' }).click();
  await expect(page.locator('[data-setting="policy.agentsDir"]').getByRole('alert')).toBeVisible();
  expect(existsSync(join(ALPHA_DIR, '.agents'))).toBe(true);
  await folder.fill('team-rules');
  await bar.getByRole('button', { name: 'Save changes' }).click();
  await expect(move).toContainText('The folder .agents on the server machine is renamed to team-rules');
  await move.getByRole('button', { name: 'Cancel' }).click();
  await expect(bar).toContainText('1 unsaved change');
  expect(existsSync(join(ALPHA_DIR, 'team-rules'))).toBe(false);
  await bar.getByRole('button', { name: 'Save changes' }).click();
  await move.getByRole('button', { name: 'Save and move' }).click();
  await expect(bar).toHaveCount(0);
  expect(existsSync(join(ALPHA_DIR, 'team-rules'))).toBe(true);
  expect(existsSync(join(ALPHA_DIR, '.agents'))).toBe(false);
  expect(axJson().policy.agentsDir).toBe('team-rules');
  // And back, so the rest of the story finds the rules where they were.
  await folder.fill('.agents');
  await bar.getByRole('button', { name: 'Save changes' }).click();
  await move.getByRole('button', { name: 'Save and move' }).click();
  await expect(bar).toHaveCount(0);
  expect(existsSync(join(ALPHA_DIR, '.agents'))).toBe(true);
  expect(existsSync(join(ALPHA_DIR, 'team-rules'))).toBe(false);
  // Back to how it was, so the rest of the story is not affected.
  await review.click();
  await storage.selectOption('files');
  await bar.getByRole('button', { name: 'Save changes' }).click();
  await expect(bar).toHaveCount(0);
  expect(axJson().policy.requireReview).toBe(false);
  expect(axJson().policy.storage).toBe('files');

  // E2: nothing is exported yet; the check waits for a bundle.
  expect(existsSync(bundle)).toBe(false);
  await sections.getByRole('button', { name: 'Knowledge export' }).click();
  const panel = page.getByRole('region', { name: 'Knowledge export' });
  const status = panel.getByTestId('knowledge-status');
  await expect(status).toContainText('.ax/knowledge');
  await expect(status).toContainText('no bundle yet');
  await expect(panel.getByRole('button', { name: 'Check the bundle' })).toBeDisabled();

  // The export asks first, names the environment and the folder, and Cancel writes nothing.
  await panel.getByRole('button', { name: 'Export', exact: true }).click();
  const ask = page.getByRole('dialog', { name: 'Export the knowledge of Alpha admin?' });
  await expect(ask).toContainText('A bundle is written to .ax/knowledge on that machine.');
  await ask.getByRole('button', { name: 'Cancel' }).click();
  await expect(ask).toHaveCount(0);
  expect(existsSync(bundle)).toBe(false);

  await panel.getByRole('button', { name: 'Export', exact: true }).click();
  await ask.getByRole('button', { name: 'Export', exact: true }).click();
  await expect(panel.getByTestId('knowledge-exported')).toContainText(/Exported \d+ pages? to \.ax\/knowledge\./);
  expect(existsSync(bundle)).toBe(true);
  await expect(status).toContainText('bundle written just now');

  // The check reads the bundle that was just written.
  await panel.getByRole('button', { name: 'Check the bundle' }).click();
  await expect(panel.getByTestId('knowledge-checked')).toContainText(/\d+ pages?/);
  // No answer showed a path of the server machine.
  await expect(panel).not.toContainText(ALPHA_DIR);
  // A second export says the bundle is replaced.
  await panel.getByRole('button', { name: 'Export', exact: true }).click();
  await expect(ask).toContainText('The bundle in .ax/knowledge on that machine is replaced.');
  await ask.getByRole('button', { name: 'Cancel' }).click();

  // L3: publishing is offered only when the project sets a wiki remote.
  await expect(panel.getByTestId('wiki-off')).toBeVisible();
  await expect(panel.getByRole('button', { name: 'Publish to wiki' })).toHaveCount(0);
  const wiki = realpathSync(mkdtempSync(join(tmpdir(), 'ax-e2e-wiki-')));
  const before = readFileSync(join(ALPHA_DIR, 'ax.json'), 'utf8');
  try {
    execFileSync('git', ['init', '--bare', '-q', wiki]);
    writeFileSync(join(ALPHA_DIR, 'ax.json'), JSON.stringify({ ...JSON.parse(before), okf: { azdoWiki: { enabled: true, remote: wiki, subdir: 'ax-knowledge' } } }));
    await sections.getByRole('button', { name: 'Status' }).click();
    await sections.getByRole('button', { name: 'Knowledge export' }).click();
    const commits = () => execFileSync('git', ['rev-list', '--all', '--count'], { cwd: wiki }).toString().trim();
    // A preview changes nothing.
    await panel.getByRole('button', { name: 'Preview' }).click();
    await expect(panel.getByTestId('knowledge-published')).toContainText(/A publish would copy \d+ pages? to the wiki, under ax-knowledge\. Nothing was changed\./);
    expect(commits()).toBe('0');
    // The real thing asks first and says whose credentials push.
    await panel.getByRole('button', { name: 'Publish to wiki' }).click();
    const publish = page.getByRole('dialog', { name: 'Publish the knowledge of Alpha admin to its wiki?' });
    await expect(publish).toContainText('with the git credentials of the server machine');
    await publish.getByRole('button', { name: 'Cancel' }).click();
    expect(commits()).toBe('0');
    await panel.getByRole('button', { name: 'Publish to wiki' }).click();
    await publish.getByRole('button', { name: 'Publish', exact: true }).click();
    await expect(panel.getByTestId('knowledge-published')).toContainText(/Published \d+ pages? to the wiki, under ax-knowledge\./);
    expect(commits()).toBe('1');
    // The address of the remote is never shown.
    await expect(panel).not.toContainText(wiki);
  } finally {
    writeFileSync(join(ALPHA_DIR, 'ax.json'), before);
    rmSync(wiki, { recursive: true, force: true });
    rmSync(join(ALPHA_DIR, '.ax', 'wiki-okf'), { recursive: true, force: true });
  }

  // E3: the neural status is shown, read-only.
  await sections.getByRole('button', { name: 'Status' }).click();
  const neural = page.getByTestId('neural-facts');
  await expect(neural).toContainText('Model');
  await expect(neural).toContainText('Ranking');
  await expect(neural.getByRole('button')).toHaveCount(0);
  await expect(neural.getByRole('textbox')).toHaveCount(0);
});

test('slices F and L: the plugins of the project are listed, and an admin trusts one after seeing what it runs', async ({ page }) => {
  // docs/specs/remote-admin-settings-rest/SPEC-F.md and SPEC-L.md (L1).
  const folder = join(ALPHA_DIR, '.ax', 'plugins', 'proto');
  // The sandbox has its own home folder, so this is not the trust store of this computer.
  const trustStore = join(homedir(), '.ax', 'plugin-trust.json');
  expect(homedir()).not.toBe(userInfo().homedir);
  await page.goto('/#/system/settings');
  const sections = page.getByRole('navigation', { name: 'Settings sections' });
  await sections.getByRole('button', { name: 'Plugins' }).click();
  const panel = page.getByRole('region', { name: 'Plugins' });
  await expect(panel.getByTestId('plugins-summary')).toHaveText('This project has no plugins.');
  await expect(panel.getByTestId('plugins')).toHaveCount(0);
  // No Sharing section exists: sharing is done on the machine itself.
  await expect(sections.getByRole('button', { name: /Sharing/ })).toHaveCount(0);

  mkdirSync(folder, { recursive: true });
  writeFileSync(join(folder, 'plugin.toml'), 'name = "proto"\nextensions = [".proto", ".pb"]\ncommand = "/opt/tools/extract"\nargs = ["--mode", "fast"]\n');
  try {
    await sections.getByRole('button', { name: 'Status' }).click();
    await sections.getByRole('button', { name: 'Plugins' }).click();
    await expect(panel.getByTestId('plugins-summary')).toHaveText('1 plugin, not trusted to run.');
    const row = panel.getByRole('row', { name: /proto/ });
    await expect(row).toContainText('.proto');
    await expect(row).toContainText('.pb');
    await expect(row).toContainText('Program');
    // The admin sees what would run before trusting it.
    await expect(row).toContainText('/opt/tools/extract --mode fast');
    await expect(row).toContainText('not trusted');
    await expect(panel).not.toContainText(ALPHA_DIR);

    // Trust asks first and shows the command; Cancel trusts nothing.
    await row.getByRole('button', { name: 'Trust proto' }).click();
    const ask = page.getByRole('dialog', { name: 'Let proto run on Alpha admin?' });
    await expect(ask).toContainText('The server will start this program with its own rights for every matching file: /opt/tools/extract --mode fast');
    await ask.getByRole('button', { name: 'Cancel' }).click();
    await expect(row).toContainText('not trusted');
    expect(existsSync(trustStore)).toBe(false);
    await row.getByRole('button', { name: 'Trust proto' }).click();
    await ask.getByRole('button', { name: 'Trust', exact: true }).click();
    await expect(panel.getByTestId('plugins-summary')).toHaveText('1 plugin, trusted to run.');
    expect(readFileSync(trustStore, 'utf8')).toContain('proto');

    // A changed plugin loses its trust without anybody asking.
    writeFileSync(join(folder, 'extra.sh'), 'echo changed\n');
    await sections.getByRole('button', { name: 'Status' }).click();
    await sections.getByRole('button', { name: 'Plugins' }).click();
    await expect(panel.getByTestId('plugins-summary')).toHaveText('1 plugin, not trusted to run.');

    // Trusted again, then untrusted on purpose.
    await row.getByRole('button', { name: 'Trust proto' }).click();
    await ask.getByRole('button', { name: 'Trust', exact: true }).click();
    await expect(panel.getByTestId('plugins-summary')).toHaveText('1 plugin, trusted to run.');
    await row.getByRole('button', { name: 'Stop trusting proto' }).click();
    await page.getByRole('dialog', { name: 'Stop trusting proto?' }).getByRole('button', { name: 'Stop trusting' }).click();
    await expect(panel.getByTestId('plugins-summary')).toHaveText('1 plugin, not trusted to run.');
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
});

test('slice H: an admin adds a vault folder, imports it, stops importing and removes it', async ({ page }) => {
  // docs/specs/remote-admin-settings-rest/SPEC-H.md, option C.
  const notes = realpathSync(mkdtempSync(join(tmpdir(), 'ax-e2e-vault-')));
  writeFileSync(join(notes, 'launch.md'), '# Launch\n\nThe launch code word is tangerine-harbor.\n');
  const listFile = join(ALPHA_DIR, '.ax', 'vault-folders.json');
  const saved = () => (existsSync(listFile) ? JSON.parse(readFileSync(listFile, 'utf8')) : []);
  try {
    await page.goto('/#/system/settings');
    const sections = page.getByRole('navigation', { name: 'Settings sections' });
    await sections.getByRole('button', { name: 'Vault folders' }).click();
    const panel = page.getByRole('region', { name: 'Vault folders' });
    await expect(panel.getByTestId('vault-empty')).toBeVisible();

    // The form refuses what the server would refuse, before any call.
    const name = panel.getByRole('textbox', { name: 'Name' });
    const path = panel.getByRole('textbox', { name: 'Path on the server machine' });
    const add = panel.getByRole('button', { name: 'Add folder' });
    await name.fill('bad/name');
    await path.fill(notes);
    await add.click();
    await expect(panel.getByRole('alert')).toContainText('Use letters, digits, spaces, - and _ only.');
    await name.fill('Team notes');
    await path.fill('relative/notes');
    await add.click();
    await expect(panel.getByRole('alert')).toContainText('Enter an absolute path');
    // A folder that does not exist is refused by the server, and nothing is saved.
    await path.fill(join(notes, 'missing'));
    await add.click();
    await expect(panel.getByRole('alert')).toContainText('the folder does not exist');
    expect(saved()).toEqual([]);

    // Adding with import asks first and says what importing means; Cancel adds nothing.
    await path.fill(notes);
    await panel.getByRole('checkbox', { name: 'Import its text files as memories' }).check();
    await add.click();
    const ask = page.getByRole('dialog');
    await expect(ask).toContainText(`Import ${notes} into Alpha admin?`);
    await expect(ask).toContainText('Every text file in that folder on the server machine becomes a memory');
    await ask.getByRole('button', { name: 'Cancel' }).click();
    expect(saved()).toEqual([]);
    await add.click();
    await ask.getByRole('button', { name: 'Add and import' }).click();
    const row = panel.getByRole('row', { name: /Team notes/ });
    await expect(row).toContainText(notes);
    await expect(row.getByRole('switch', { name: 'Import Team notes' })).toHaveAttribute('aria-checked', 'true');
    await expect(panel.getByTestId('vault-result')).toHaveText('1 added.');
    expect(saved()).toEqual([{ name: 'Team notes', path: notes, index: true }]);
    await expect(name).toHaveValue('');

    // A sync with nothing new says so; a changed file is picked up.
    await row.getByRole('button', { name: 'Sync' }).click();
    await expect(panel.getByTestId('vault-result')).toHaveText('Nothing changed.');
    writeFileSync(join(notes, 'launch.md'), '# Launch\n\nThe launch code word is now walnut-meridian.\n');
    await row.getByRole('button', { name: 'Sync' }).click();
    await expect(panel.getByTestId('vault-result')).toHaveText('1 updated.');

    // Switching import off asks first and says the memories go.
    await row.getByRole('switch', { name: 'Import Team notes' }).click();
    await expect(ask).toContainText('Stop importing Team notes?');
    await expect(ask).toContainText('The memories that came from this folder are deleted from Alpha admin.');
    await ask.getByRole('button', { name: 'Stop importing' }).click();
    await expect(row.getByRole('switch', { name: 'Import Team notes' })).toHaveAttribute('aria-checked', 'false');
    await expect(row.getByRole('button', { name: 'Sync' })).toBeDisabled();
    expect(saved()).toEqual([{ name: 'Team notes', path: notes, index: false }]);

    // Removing asks first; the folder on disk stays.
    await row.getByRole('button', { name: 'Remove' }).click();
    await expect(ask).toContainText('Remove Team notes from Alpha admin?');
    await expect(ask).toContainText('It leaves the list. The folder on the server machine is not touched.');
    await ask.getByRole('button', { name: 'Remove', exact: true }).click();
    await expect(panel.getByTestId('vault-empty')).toBeVisible();
    expect(saved()).toEqual([]);
    expect(existsSync(join(notes, 'launch.md'))).toBe(true);
  } finally {
    rmSync(notes, { recursive: true, force: true });
  }
});

test('slice I: a received rule waits for review, and an admin decides on the text that was shown', async ({ page }) => {
  // docs/specs/remote-admin-settings-rest/SPEC-I.md.
  const pending = join(ALPHA_DIR, '.ax', 'policy', 'pending', 'rules');
  const staged = join(pending, 'e2e-review.mdc');
  const stage = (body: string) => {
    mkdirSync(pending, { recursive: true });
    writeFileSync(staged, `---\nid: e2e-review\nlevel: INFO\nalwaysApply: true\nstatus: pending\n---\n${body}\n`);
  };
  await page.goto('/#/system/settings');
  const sections = page.getByRole('navigation', { name: 'Settings sections' });
  const reopen = async () => {
    await sections.getByRole('button', { name: 'Status' }).click();
    await sections.getByRole('button', { name: 'Review', exact: true }).click();
  };
  await sections.getByRole('button', { name: 'Review', exact: true }).click();
  const panel = page.getByRole('region', { name: 'Review' });
  await expect(panel.getByTestId('review-summary')).toHaveText('Nothing waits for review.');

  try {
    // A received file that is not a valid rule is said to be unreadable, not hidden.
    mkdirSync(pending, { recursive: true });
    writeFileSync(join(pending, 'e2e-broken.mdc'), '---\nid: e2e-broken\nlevel: NOPE\n---\nBody.\n');
    await reopen();
    await expect(panel.getByTestId('review-invalid')).toContainText('e2e-broken');
    await expect(panel.getByTestId('review-summary')).toHaveText('Nothing waits for review.');
    rmSync(join(pending, 'e2e-broken.mdc'), { force: true });

    stage('Say tangerine before every launch.');
    await reopen();
    await expect(panel.getByTestId('review-invalid')).toHaveCount(0);
    await expect(panel.getByTestId('review-summary')).toHaveText('1 item waits for review.');
    const row = panel.getByRole('row', { name: /e2e-review/ });
    await expect(row).toContainText('new');
    // The queue does not show the text or where the file is on the server.
    await expect(panel).not.toContainText('tangerine');
    await expect(panel).not.toContainText(ALPHA_DIR);

    // One item: the received text, nothing active to compare with.
    await row.getByRole('button', { name: 'Review the rule e2e-review' }).click();
    const item = panel.getByTestId('review-item');
    await expect(item.getByTestId('review-incoming')).toContainText('Say tangerine before every launch.');
    await expect(item.getByTestId('review-current')).toHaveCount(0);

    // The staged text changes behind the reviewer's back: the approval is refused.
    stage('Say walnut before every launch.');
    await item.getByRole('button', { name: 'Approve' }).click();
    const approve = page.getByRole('dialog', { name: 'Approve the rule e2e-review?' });
    await expect(approve).toContainText('It becomes active: every agent of Alpha admin receives it from now on.');
    await approve.getByRole('button', { name: 'Approve', exact: true }).click();
    await expect(panel.getByRole('alert')).toContainText('Policy changed since inspection');
    await expect(item.getByTestId('review-incoming')).toContainText('tangerine');

    // Looked at again, the new text is approved and leaves the queue.
    await item.getByRole('button', { name: 'Back to the queue' }).click();
    await reopen();
    await row.getByRole('button', { name: 'Review the rule e2e-review' }).click();
    await expect(item.getByTestId('review-incoming')).toContainText('Say walnut before every launch.');
    await item.getByRole('button', { name: 'Approve' }).click();
    await approve.getByRole('button', { name: 'Approve', exact: true }).click();
    await expect(panel.getByTestId('review-summary')).toHaveText('Nothing waits for review.');
    expect(existsSync(staged)).toBe(false);

    // Another version of the same rule is a replacement: both texts side by side, then rejected.
    stage('Say cedar before every launch.');
    await reopen();
    await expect(row).toContainText('replaces the active one');
    await row.getByRole('button', { name: 'Review the rule e2e-review' }).click();
    await expect(item.getByTestId('review-current')).toContainText('Say walnut before every launch.');
    await expect(item.getByTestId('review-incoming')).toContainText('Say cedar before every launch.');
    await expect(item).toContainText('Differs in:');
    await item.getByRole('button', { name: 'Reject' }).click();
    const reject = page.getByRole('dialog', { name: 'Reject the rule e2e-review?' });
    await expect(reject).toContainText('The active version stays as it is.');
    await reject.getByRole('button', { name: 'Cancel' }).click();
    expect(existsSync(staged)).toBe(true);
    await item.getByRole('button', { name: 'Reject' }).click();
    await reject.getByRole('button', { name: 'Reject', exact: true }).click();
    await expect(panel.getByTestId('review-summary')).toHaveText('Nothing waits for review.');
    expect(existsSync(staged)).toBe(false);
  } finally {
    rmSync(staged, { force: true });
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
  await page.getByRole('button', { name: 'Connections', exact: true }).click();
  await connections(page).getByRole('option', { name: /beta/ }).click();
  await connections(page).getByRole('button', { name: 'Switch to this' }).click();
  await connections(page).getByRole('button', { name: 'Done' }).click();
  await expect(page.getByTestId('active-name')).toHaveText('127.0.0.1 / beta');
  await expect((await search(page, 'added_while_testing')).getByText('added.rs')).toHaveCount(0);
  await expect(await search(page, 'remote_fixture')).toContainText('remote_fixture');
});

test('index stats: Refresh now syncs, the pill says when the index was checked, and stored source never passes 100%', async ({ page }) => {
  // On the admin connection, which may sync.
  await page.goto('/#/overview');
  await expect(page.getByTestId('active-name')).toBeVisible();
  if ((await page.getByTestId('active-name').textContent()) !== 'Alpha admin') {
    await page.getByRole('button', { name: 'Connections', exact: true }).click();
    await connections(page).getByRole('option', { name: /Alpha admin/ }).click();
    await connections(page).getByRole('button', { name: 'Switch to this' }).click();
    await expect(connections(page).getByRole('status')).toHaveText('Switched to Alpha admin.');
    await connections(page).getByRole('button', { name: 'Done' }).click();
  }
  await expect(page.getByTestId('access-level')).toHaveText('admin access');
  const syncsBefore = await callCount(page, 'ax_sync');
  await page.goto('/#/activity/stats');
  const pill = visible(page).locator('.env-fresh');
  await expect(pill).toBeVisible();
  await visible(page).getByRole('button', { name: 'Refresh now' }).click();
  // An admin connection may sync: the button checks the files, then reloads the numbers.
  await expect(page.getByText(/Index (checked: no files changed|synced: )/)).toBeVisible();
  await expect(pill).toContainText(/Checked (just now|\d+ (s|sec|min))/);
  await expect(pill).toContainText('up to date');
  await expect(visible(page).getByRole('button', { name: 'Refresh now' })).toBeEnabled();
  const ring = visible(page).getByRole('img', { name: /^Source stored: \d+ percent$/ });
  if (await ring.count()) {
    const percentShown = Number((await ring.getAttribute('aria-label'))?.match(/(\d+) percent/)?.[1]);
    expect(percentShown).toBeLessThanOrEqual(100);
  }
  await shot(page, 'index-stats-refresh');
  expect(await callCount(page, 'ax_sync')).toBe(syncsBefore + 1);
  // Files and the Overview give that same check as the age of the index, not the
  // time the newest file was indexed: that one stands still while nobody edits.
  await page.goto('/#/code/files');
  const age = visible(page).getByTestId('files-index-age');
  await expect(age).toHaveText(/^checked (just now|\d+ min ago)$/i);
  await expect(age).toHaveAttribute('title', /Last checked against the files: .+\nNewest file indexed: /);
  await page.goto('/#/overview');
  await expect(visible(page).getByText(/Index checked (just now|\d+ min ago)\./)).toBeVisible();
});

test('A7: removing connections deletes them, another one becomes active, and the last removal returns to the connect screen', async ({ page }) => {
  await page.goto('/');
  const remove = async (name: RegExp) => {
    await page.getByRole('button', { name: 'Connections', exact: true }).click();
    await connections(page).getByRole('option', { name }).click();
    await connections(page).getByRole('button', { name: 'Remove', exact: true }).click();
    const ask = page.getByRole('dialog', { name: /^Remove / });
    await expect(ask).toContainText('Its saved credential is deleted');
    await ask.getByRole('button', { name: 'Remove', exact: true }).click();
  };
  // Removing the active connection activates the first remaining one. An earlier test may have
  // left another connection active (the index stats test goes back to Alpha admin), so beta is
  // made the active one here first.
  await expect(page.getByTestId('active-name')).toBeVisible();
  if ((await page.getByTestId('active-name').textContent()) !== '127.0.0.1 / beta') {
    await page.getByRole('button', { name: 'Connections', exact: true }).click();
    await connections(page).getByRole('option', { name: /beta/ }).click();
    await connections(page).getByRole('button', { name: 'Switch to this' }).click();
    await connections(page).getByRole('button', { name: 'Done' }).click();
    await expect(page.getByTestId('active-name')).toHaveText('127.0.0.1 / beta');
  }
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

test('focus lap: the text boxes of the connect screen get it too', async ({ page }) => {
  // docs/specs/admin-focus-lap/SPEC.md, scenario F3 for the screen without an environment.
  await page.goto('/');
  await expect(page.getByTestId('connect-screen')).toBeVisible();
  await expect(page.getByLabel('Address')).toBeVisible();
  const { checked, wrong } = await sweepLaps(page);
  expect(wrong).toEqual([]);
  expect(checked).toBeGreaterThanOrEqual(3);
});

test('slice L: an admin stops the server, after a clear question, and the admin says so', async ({ page, request }) => {
  // docs/specs/remote-admin-settings-rest/SPEC-L.md (L4). Last on purpose: nothing answers afterwards.
  const health = `${new URL(ALPHA).origin}/health`;
  expect((await request.get(health)).status()).toBe(200);
  await page.goto('/');
  await fillConnection(page, ALPHA, ADMIN_KEY, 'Alpha admin');
  await page.getByRole('button', { name: 'Connect', exact: true }).click();
  await expect(nav(page)).toBeVisible();
  await page.goto('/#/system/settings');
  await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Status' }).click();
  const zone = page.getByTestId('stop-server');
  await expect(zone).toContainText('It cannot be started again from ax-admin.');

  // The question says who is cut off; Cancel stops nothing.
  await zone.getByRole('button', { name: /Stop the server/ }).click();
  const ask = page.getByRole('dialog', { name: 'Stop the server of Alpha admin?' });
  await expect(ask).toContainText('for all 2 projects it serves and for every connected agent');
  await expect(ask).toContainText('cannot start the server again');
  await ask.getByRole('button', { name: 'Cancel' }).click();
  expect((await request.get(health)).status()).toBe(200);
  await expect(page.getByTestId('server-stopped')).toHaveCount(0);

  await zone.getByRole('button', { name: /Stop the server/ }).click();
  await ask.getByRole('button', { name: 'Stop the server', exact: true }).click();
  await expect(page.getByTestId('server-stopped')).toContainText('The server of Alpha admin is stopping.');
  await expect(zone).toHaveCount(0);
  // The server really is gone.
  await expect.poll(async () => request.get(health, { timeout: 2000 }).then((r) => r.status(), () => 0), { timeout: 30_000 }).toBe(0);
});

