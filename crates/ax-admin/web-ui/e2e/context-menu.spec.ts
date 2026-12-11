import AxeBuilder from '@axe-core/playwright';
import { expect, test, type APIRequestContext, type Page } from '@playwright/test';

// The menu of a row (right click, Menu key, Shift+F10) on Rules, Skills and Agents, and changing a
// rule or skill outside the project scope with the right to change global policy
// (docs/specs/admin-context-menus/SPEC.md).
// Run on its own: AX_E2E_PLAYWRIGHT_ARGS="e2e/context-menu.spec.ts" tools/ax-admin-e2e.sh AX AX_ADMIN
test.describe.configure({ mode: 'serial' });

const env = (name: string): string => {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is not set; run tools/ax-admin-e2e.sh`);
  return value;
};
const ALPHA = env('AX_E2E_ALPHA_URL');
const ADMIN_KEY = env('AX_E2E_ADMIN_KEY');
const CONTEXT_KEY = env('AX_E2E_CONTEXT_KEY');
const RULE = 'e2e-private-rule';
const SKILL = 'e2e-company-skill';
const AGENT = 'e2e-menu-agent';

const nav = (page: Page) => page.getByRole('navigation', { name: 'Main navigation' });
const frame = (page: Page) => page.locator('.page-frame:not([hidden])');
const shot = async (page: Page, name: string) => {
  const dir = process.env.AX_E2E_SCREENSHOTS;
  if (dir) await page.screenshot({ path: `${dir}/${name}.png` });
};

type Answer = { result: { isError?: boolean; content?: { text?: string }[]; structuredContent?: Record<string, unknown> } };

/** Calls a tool as the admin key, the way another client would. */
async function caller(request: APIRequestContext) {
  const headers = { authorization: `Bearer ${ADMIN_KEY}`, accept: 'application/json, text/event-stream' };
  const opened = await request.post(ALPHA, {
    headers,
    data: { jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocolVersion: '2025-11-25', capabilities: {}, clientInfo: { name: 'e2e', version: '1' } } },
  });
  const session = opened.headers()['mcp-session-id'] ?? '';
  return async (name: string, args: Record<string, unknown>) => {
    const answer = await request.post(ALPHA, {
      headers: { ...headers, 'mcp-session-id': session, 'mcp-protocol-version': '2025-11-25' },
      data: { jsonrpc: '2.0', id: 2, method: 'tools/call', params: { name, arguments: args } },
    });
    return await answer.json() as Answer;
  };
}

const stored = (answer: Answer) => (answer.result.structuredContent?.item ?? {}) as { frontmatter: Record<string, unknown>; body: string };

test.beforeEach(async ({ page, context }) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.addInitScript(() => window.localStorage.setItem('ax-admin:mode', 'pro'));
});

async function connect(page: Page, key: string, name: string) {
  await page.goto('/');
  const fresh = page.getByTestId('connect-screen');
  await expect(fresh.or(nav(page))).toBeVisible();
  // The connection of an earlier test in this file is still the active one.
  if (!(await fresh.isVisible()) && (await page.getByTestId('active-name').textContent()) === name) return;
  if (!(await fresh.isVisible())) {
    await page.getByRole('button', { name: 'Connections', exact: true }).click();
    await page.getByRole('dialog', { name: 'Connections' }).getByRole('button', { name: 'Add connection' }).click();
  }
  await page.getByLabel('Address').fill(ALPHA);
  await page.getByRole('textbox', { name: 'API key' }).fill(key);
  await page.getByLabel(/^Name/).fill(name);
  if (await fresh.isVisible()) {
    await page.getByRole('button', { name: 'Connect', exact: true }).click();
  } else {
    await page.getByRole('button', { name: 'Save and connect' }).click();
    const dialog = page.getByRole('dialog', { name: 'Connections' });
    await expect(dialog.getByRole('option', { selected: true })).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(dialog).toBeHidden();
  }
  await expect(page.getByTestId('active-name')).toHaveText(name);
}

const rowOf = (page: Page, id: string) => frame(page).locator(`[data-id="${id}"]`);
const menuOf = (page: Page, id: string) => page.getByRole('menu', { name: `Actions for ${id}` });

test('A, B, C: an owner changes a private rule from the Rules page, by menu and by keyboard', async ({ page, request }) => {
  const call = await caller(request);
  // A1, A2: the admin grant may write outside the project; the rule goes to the private scope of the machine.
  const can = await call('ax_global_policy', { action: 'describe' });
  expect(can.result.structuredContent?.policyScopes).toEqual(['company', 'workspace', 'private_user', 'private_project']);
  const made = await call('ax_policy_manage', {
    action: 'save', kind: 'rule',
    item: { frontmatter: { id: RULE, level: 'CRITICAL', alwaysApply: true, scope: 'private_user' }, body: '# English only\n\nEvery answer is in English.\n' },
  });
  expect(made.result.isError ?? false, JSON.stringify(made.result.content)).toBe(false);
  expect(stored(made).frontmatter.scope).toBe('private_user');

  await connect(page, ADMIN_KEY, 'Alpha owner');
  await page.goto(`/#/shared/rules/${RULE}`);
  const row = rowOf(page, RULE);
  await expect(row).toBeVisible();

  // C1: the open rule can be changed, and the page says how far a change reaches.
  const detail = frame(page).locator('.detail-card');
  await expect(detail.getByRole('note')).toContainText('Private, user scope: a change here applies to every project of its user');
  await expect(detail.getByRole('button', { name: 'Edit' })).toBeEnabled();
  await expect(row.getByRole('switch')).toBeEnabled();

  // B1: a right click opens the menu at the row; every action is there and none is blocked.
  await row.click({ button: 'right' });
  const menu = menuOf(page, RULE);
  await expect(menu).toBeVisible();
  await expect(menu.getByRole('menuitem')).toHaveText([
    'Open', 'Edit', 'Switch off', 'Duplicate', /^Link to another rule or skill/, 'Select', 'Copy name', 'Copy link', 'Copy rule text', 'Delete',
  ]);
  // A link is written into a project item only, and the menu says so instead of hiding the action.
  await expect(menu.getByRole('menuitem', { name: /^Link to another/ })).toHaveAttribute('aria-disabled', 'true');
  await expect(menu.getByRole('menuitem', { name: /^Link to another/ })).toContainText('A link can be made from a project rule or skill only.');
  await expect(menu.locator('[aria-disabled="true"]')).toHaveCount(1);
  await expect(menu.getByRole('menuitem', { name: 'Open' })).toBeFocused();
  const scan = await new AxeBuilder({ page }).include('.ctx-menu').analyze();
  expect(scan.violations.map((v) => v.id)).toEqual([]);
  await shot(page, 'ax-admin-detail-rule-menu');

  // B4: Escape closes it and the row has the focus again.
  await page.keyboard.press('Escape');
  await expect(menu).toHaveCount(0);
  await expect(row).toBeFocused();

  // B4: Shift+F10 opens it from the keyboard; the arrow keys move, a letter jumps, Enter runs.
  await page.keyboard.press('Shift+F10');
  await expect(menu.getByRole('menuitem', { name: 'Open' })).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(menu.getByRole('menuitem', { name: 'Delete' })).toBeFocused();
  await page.keyboard.press('Home');
  await page.keyboard.press('e');
  await expect(menu.getByRole('menuitem', { name: 'Edit' })).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(menu).toHaveCount(0);

  // C2: the editor keeps the scope, asks before a change that reaches other projects, and saves there.
  const editor = page.getByRole('dialog', { name: `Edit ${RULE}` });
  await expect(editor).toContainText('Private, user scope: it applies to every project of its user');
  await expect(editor.getByLabel(/^Scope/)).toBeDisabled();
  await expect(editor.getByLabel(/^Scope/)).toHaveValue('private_user');
  await expect(editor.locator('#edit-body')).toHaveValue(/Every answer is in English\./);
  await editor.locator('#edit-body').fill('# English only\n\nEvery answer and every commit message is in English.\n');
  await shot(page, 'ax-admin-detail-rule-private-edit');
  await editor.getByRole('button', { name: 'Save' }).click();
  const ask = page.getByRole('dialog', { name: `Save ${RULE} in Private, user scope?` });
  await expect(ask).toContainText('not to this project alone');
  await ask.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(editor).toHaveCount(0);
  await expect(page.locator('.toast-stack')).toContainText(`${RULE} is saved.`);
  const saved = stored(await call('ax_policy_manage', { action: 'get', kind: 'rule', id: RULE }));
  expect(saved.body).toContain('every commit message');
  expect(saved.frontmatter.scope).toBe('private_user');

  // B1: Switch off from the menu.
  await row.click({ button: 'right' });
  await menu.getByRole('menuitem', { name: 'Switch off' }).click();
  await expect(row.getByRole('switch')).not.toBeChecked();
  await expect.poll(async () => stored(await call('ax_policy_manage', { action: 'get', kind: 'rule', id: RULE })).frontmatter.enabled).toBe(false);

  // B1: Copy name puts the id on the clipboard.
  await row.click({ button: 'right' });
  await menuOf(page, RULE).getByRole('menuitem', { name: 'Copy name' }).click();
  await expect(page.locator('.toast-stack')).toContainText('The name is copied.');
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(RULE);

  // B5: Duplicate opens a new item with a free name, in the project.
  await row.click({ button: 'right' });
  await menuOf(page, RULE).getByRole('menuitem', { name: 'Duplicate' }).click();
  const copy = page.getByRole('dialog', { name: `Copy of ${RULE}` });
  await expect(copy.getByLabel('Id')).toHaveValue(`${RULE}-copy`);
  await expect(copy.getByLabel(/^Scope/)).toHaveValue('project');
  await expect(copy.locator('#edit-body')).toHaveValue(/every commit message/);
  await copy.getByRole('button', { name: 'Save' }).click();
  await expect(copy).toHaveCount(0);
  await expect(rowOf(page, `${RULE}-copy`)).toBeVisible();
  expect(stored(await call('ax_policy_manage', { action: 'get', kind: 'rule', id: `${RULE}-copy` })).frontmatter.scope).toBe('project');

  // C3: Delete asks, names the scope, and removes the rule on the server.
  await row.click({ button: 'right' });
  await menuOf(page, RULE).getByRole('menuitem', { name: 'Delete' }).click();
  const remove = page.getByRole('dialog', { name: `Delete ${RULE}?` });
  await expect(remove).toContainText('Private, user scope: it applies to every project of its user');
  await remove.getByRole('button', { name: 'Delete', exact: true }).click();
  await expect(row).toHaveCount(0);
  expect((await call('ax_policy_manage', { action: 'get', kind: 'rule', id: RULE })).result.isError).toBe(true);
  await call('ax_policy_manage', { action: 'delete', kind: 'rule', id: `${RULE}-copy` });
});

test('B, C: a company skill has the same menu and can be changed', async ({ page, request }) => {
  const call = await caller(request);
  const made = await call('ax_policy_manage', {
    action: 'save', kind: 'skill',
    item: { frontmatter: { name: SKILL, description: 'How this company ships.', scope: 'company' }, body: '# Shipping\n\n1. Tag.\n2. Publish.\n' },
  });
  expect(made.result.isError ?? false, JSON.stringify(made.result.content)).toBe(false);

  await connect(page, ADMIN_KEY, 'Alpha owner');
  await page.goto(`/#/shared/skills/${SKILL}`);
  const row = rowOf(page, SKILL);
  await expect(row).toBeVisible();
  await expect(frame(page).locator('.detail-card').getByRole('note')).toContainText('Company scope: a change here applies to every project on the computer');

  // The Menu key opens the menu of the focused row.
  await row.focus();
  await page.keyboard.press('ContextMenu');
  const menu = menuOf(page, SKILL);
  await expect(menu.getByRole('menuitem', { name: 'Copy skill text' })).toBeVisible();
  await menu.getByRole('menuitem', { name: 'Copy skill text' }).click();
  await expect(page.locator('.toast-stack')).toContainText(`The text of ${SKILL} is copied.`);
  expect(await page.evaluate(() => navigator.clipboard.readText())).toContain('1. Tag.');

  await row.click({ button: 'right' });
  await menu.getByRole('menuitem', { name: 'Edit' }).click();
  const editor = page.getByRole('dialog', { name: `Edit ${SKILL}` });
  await editor.getByLabel('Description').fill('How this company ships a release.');
  await editor.getByRole('button', { name: 'Save' }).click();
  await page.getByRole('dialog', { name: `Save ${SKILL} in Company scope?` }).getByRole('button', { name: 'Save', exact: true }).click();
  await expect(editor).toHaveCount(0);
  const saved = stored(await call('ax_policy_manage', { action: 'get', kind: 'skill', id: SKILL }));
  expect(saved.frontmatter.description).toBe('How this company ships a release.');
  expect(saved.frontmatter.scope).toBe('company');

  // A click outside closes an open menu without running anything.
  await row.click({ button: 'right' });
  await expect(menu).toBeVisible();
  await frame(page).getByRole('heading', { name: 'Skills', level: 1 }).click();
  await expect(menu).toHaveCount(0);

  await row.click({ button: 'right' });
  await menu.getByRole('menuitem', { name: 'Delete' }).click();
  await page.getByRole('dialog', { name: `Delete ${SKILL}?` }).getByRole('button', { name: 'Delete', exact: true }).click();
  await expect(row).toHaveCount(0);
});

test('B: an agent has a menu; an action that cannot run says why', async ({ page, request }) => {
  const call = await caller(request);
  const made = await call('ax_policy_manage', {
    action: 'save', kind: 'agent',
    item: { frontmatter: { name: AGENT, description: 'Checks a change before it ships.', tools: 'Read, Grep' }, body: 'You check a change.\n' },
  });
  expect(made.result.isError ?? false, JSON.stringify(made.result.content)).toBe(false);

  await connect(page, ADMIN_KEY, 'Alpha owner');
  await page.goto('/#/shared/agents');
  const row = frame(page).getByRole('listitem').filter({ has: page.locator(`[data-id="${AGENT}"]`) });
  await expect(row).toBeVisible();
  await row.click({ button: 'right' });
  const menu = menuOf(page, AGENT);
  await expect(menu.getByRole('menuitem')).toHaveText(['Open', 'Edit', /^Switch o(n|ff)$/, /^Duplicate/, 'Copy name', 'Copy link', 'Copy agent text', 'Delete']);
  if (process.env.AX_E2E_SEEDED !== '1') {
    // Without the orchestration module a copy cannot be made: listed, disabled, with the reason.
    const duplicate = menu.getByRole('menuitem', { name: /^Duplicate/ });
    await expect(duplicate).toHaveAttribute('aria-disabled', 'true');
    await expect(duplicate).toContainText('Copying an agent needs the orchestration module.');
    await duplicate.click();
    await expect(menu).toBeVisible();
  }
  await shot(page, 'ax-admin-detail-agent-menu');
  await menu.getByRole('menuitem', { name: 'Copy link' }).click();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toMatch(new RegExp(`#/shared/agents/${AGENT}$`));

  // The keyboard reaches the same menu from the row's button.
  await frame(page).locator(`[data-id="${AGENT}"]`).focus();
  await page.keyboard.press('Shift+F10');
  await expect(menu.getByRole('menuitem', { name: 'Open' })).toBeFocused();
  await page.keyboard.press('End');
  await page.keyboard.press('Enter');
  const remove = page.getByRole('dialog', { name: `Delete ${AGENT}?` });
  await remove.getByRole('button', { name: 'Delete', exact: true }).click();
  await expect(row).toHaveCount(0);
});

test('B2: a reading connection sees the menu with the changes blocked and the reason', async ({ page }) => {
  await connect(page, CONTEXT_KEY, 'Alpha reader');
  await page.goto('/#/shared/rules');
  const row = frame(page).locator('.policy-row').first();
  await expect(row).toBeVisible();
  const id = await row.getAttribute('data-id') ?? '';
  await row.click({ button: 'right' });
  const menu = menuOf(page, id);
  for (const name of [/^Edit/, /^Switch o(n|ff)/, /^Duplicate/, /^Delete/]) {
    const entry = menu.getByRole('menuitem', { name });
    await expect(entry).toHaveAttribute('aria-disabled', 'true');
    await expect(entry).toContainText('needs a key with the admin grant');
  }
  await expect(menu.getByRole('menuitem', { name: 'Select' })).toHaveCount(0);
  // Reading and copying stay.
  await menu.getByRole('menuitem', { name: 'Copy name' }).click();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(id);
});
