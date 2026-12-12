import { expect, test, type Page } from '@playwright/test';

// Global rules and skills, and who may change them (docs/specs/global-policy-managers, part D).
// Run on its own: AX_E2E_PLAYWRIGHT_ARGS="e2e/global-policy.spec.ts" tools/ax-admin-e2e.sh AX AX_ADMIN
// The admin key has an owner's rights; the context key is not offered the section at all.
test.describe.configure({ mode: 'serial' });

const env = (name: string): string => {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is not set; run tools/ax-admin-e2e.sh`);
  return value;
};
const ALPHA = env('AX_E2E_ALPHA_URL');
const ADMIN_KEY = env('AX_E2E_ADMIN_KEY');
const CONTEXT_KEY = env('AX_E2E_CONTEXT_KEY');
const RULE = 'e2e-global-rule';
const MANAGER = 'Gia Global';

const nav = (page: Page) => page.getByRole('navigation', { name: 'Main navigation' });
const shot = async (page: Page, name: string) => {
  const dir = process.env.AX_E2E_SCREENSHOTS;
  if (dir) await page.screenshot({ path: `${dir}/${name}.png`, fullPage: true });
};

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => window.localStorage.setItem('ax-admin:mode', 'pro'));
});

async function connect(page: Page, key: string, name: string) {
  await page.goto('/');
  const fresh = page.getByTestId('connect-screen');
  await expect(fresh.or(nav(page))).toBeVisible();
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

async function openSection(page: Page) {
  await page.goto('/#/system/settings');
  const sections = page.getByRole('navigation', { name: 'Settings sections' });
  await sections.getByRole('button', { name: 'Global policy', exact: true }).click();
  return page.getByRole('region', { name: 'Global policy' });
}

test('D1-D4: an owner creates, changes and deletes a global rule, and appoints and revokes a manager', async ({ page, request }) => {
  await connect(page, ADMIN_KEY, 'Alpha owner');

  // A member the owner can appoint, added the way Users & roles adds one.
  const headers = { authorization: `Bearer ${ADMIN_KEY}`, accept: 'application/json, text/event-stream' };
  const opened = await request.post(ALPHA, {
    headers,
    data: { jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocolVersion: '2025-11-25', capabilities: {}, clientInfo: { name: 'e2e', version: '1' } } },
  });
  const session = opened.headers()['mcp-session-id'] ?? '';
  const call = async (name: string, args: Record<string, unknown>) => {
    const answer = await request.post(ALPHA, {
      headers: { ...headers, 'mcp-session-id': session, 'mcp-protocol-version': '2025-11-25' },
      data: { jsonrpc: '2.0', id: 2, method: 'tools/call', params: { name, arguments: args } },
    });
    return await answer.json() as { result: { isError?: boolean; structuredContent?: Record<string, unknown> } };
  };
  const added = await call('ax_access', { action: 'members.add', display_name: MANAGER, roles: ['member'] });
  expect(added.result.isError ?? false).toBe(false);

  const panel = await openSection(page);
  await expect(panel.getByTestId('global-policy-summary')).toContainText(/global rule/);
  await expect(panel.getByTestId('global-policy-readonly')).toHaveCount(0);
  await expect(panel).toContainText('every project on the machine behind Alpha owner');

  // D2: a new rule. The form says what is missing; the question names the whole machine.
  await panel.getByRole('button', { name: 'New global rule' }).click();
  // The editor is a blade over the list: a dialog of its own.
  const editor = page.getByTestId('global-policy-editor');
  await expect(editor).toHaveAttribute('role', 'dialog');
  await editor.getByLabel('Id').fill(RULE);
  await editor.getByRole('button', { name: 'Create' }).click();
  await expect(editor.getByRole('alert')).toContainText('Write the text of the rule.');
  await editor.getByLabel('Text').fill('Say juniper in every project.');
  await editor.getByLabel('Always apply, whatever the prompt or file').check();
  await shot(page, 'global-policy-editor');
  await editor.getByRole('button', { name: 'Create' }).click();
  const create = page.getByRole('dialog', { name: `Create the global rule ${RULE}?` });
  await expect(create).toContainText('apply to every project on the machine behind Alpha owner');
  await create.getByRole('button', { name: 'Create', exact: true }).click();
  const row = panel.getByRole('row', { name: new RegExp(RULE) });
  await expect(row).toContainText('INFO');
  await expect(row).toContainText('Active');

  // The server holds it: another caller reads the same text.
  const got = await call('ax_global_policy', { action: 'get', kind: 'rule', id: RULE });
  expect((got.result.structuredContent?.item as { body: string }).body).toContain('Say juniper in every project.');

  // D2: an edit shows what is stored and saves on the version that was opened.
  await row.getByRole('button', { name: `Edit the global rule ${RULE}` }).click();
  await expect(editor).toHaveAccessibleName(`Edit global rule ${RULE}`);
  await expect(editor.getByLabel('Id')).toHaveValue(RULE);
  await expect(editor.getByLabel('Id')).toHaveAttribute('readonly', '');
  await expect(editor.getByLabel('Text')).toHaveValue(/Say juniper in every project\./);
  // Somebody else changes it in the meantime: this save is refused and nothing is overwritten.
  const version = got.result.structuredContent?.version as number;
  const other = await call('ax_global_policy', {
    action: 'save', kind: 'rule', expected_version: version,
    item: { frontmatter: { id: RULE, level: 'INFO', alwaysApply: true }, body: 'Say cedar in every project.' },
  });
  expect(other.result.isError ?? false).toBe(false);
  await editor.getByRole('radio', { name: 'Warning' }).click();
  await editor.getByRole('button', { name: 'Save' }).click();
  const save = page.getByRole('dialog', { name: `Save the global rule ${RULE}?` });
  await save.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(editor.getByRole('alert')).toContainText('changed since it was read');
  // Closing with unsaved changes asks first; Keep editing stays, Discard closes.
  await page.keyboard.press('Escape');
  const discard = page.getByRole('dialog', { name: 'Discard unsaved changes?' });
  await discard.getByRole('button', { name: 'Keep editing' }).click();
  await expect(editor).toBeVisible();
  await editor.getByRole('button', { name: 'Cancel' }).click();
  await discard.getByRole('button', { name: 'Discard', exact: true }).click();
  await expect(editor).toBeHidden();
  // Opened again, the change goes through.
  await row.getByRole('button', { name: `Edit the global rule ${RULE}` }).click();
  await expect(editor.getByLabel('Text')).toHaveValue(/Say cedar in every project\./);
  await editor.getByRole('radio', { name: 'Warning' }).click();
  await editor.getByRole('button', { name: 'Save' }).click();
  await save.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(editor).toBeHidden();
  await expect(row).toContainText('WARNING');
  // The filter narrows the list by kind and by text.
  await panel.getByRole('button', { name: /^Skills/ }).click();
  await expect(row).toHaveCount(0);
  await panel.getByRole('button', { name: /^All/ }).click();
  await panel.getByLabel('Filter global rules and skills').fill('juniper-nowhere');
  await expect(panel.getByTestId('global-policy-empty')).toContainText('No global rule or skill matches');
  await panel.getByLabel('Filter global rules and skills').fill(RULE);
  await expect(row).toBeVisible();
  // A click anywhere on the row opens it.
  await row.locator('td').nth(2).click();
  await expect(editor).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(editor).toBeHidden();

  // D3: the owner appoints the member, and takes it back.
  await expect(panel.getByTestId('global-policy-no-managers')).toBeVisible();
  await panel.getByLabel('Appoint a member').selectOption({ label: `${MANAGER} (member)` });
  await panel.getByRole('button', { name: 'Appoint as manager' }).click();
  const appoint = page.getByRole('dialog', { name: `Appoint ${MANAGER} as global policy manager?` });
  await expect(appoint).toContainText('every project on the machine behind Alpha owner');
  await appoint.getByRole('button', { name: 'Appoint', exact: true }).click();
  const managers = panel.getByTestId('global-policy-managers');
  await expect(managers.getByRole('row', { name: new RegExp(MANAGER) })).toContainText('member');
  await shot(page, 'global-policy');
  await managers.getByRole('button', { name: `Revoke ${MANAGER} as global policy manager` }).click();
  const revoke = page.getByRole('dialog', { name: `Revoke ${MANAGER} as global policy manager?` });
  await expect(revoke).toContainText('at once');
  await revoke.getByRole('button', { name: 'Revoke', exact: true }).click();
  await expect(panel.getByTestId('global-policy-no-managers')).toBeVisible();

  // D4: deleting asks, says where it stops applying, and removes it on the server.
  await row.getByRole('button', { name: `Delete the global rule ${RULE}` }).click();
  const remove = page.getByRole('dialog', { name: `Delete the global rule ${RULE}?` });
  await expect(remove).toContainText('It stops applying to every project on the machine behind Alpha owner.');
  await remove.getByRole('button', { name: 'Delete', exact: true }).click();
  await expect(row).toHaveCount(0);
  const gone = await call('ax_global_policy', { action: 'get', kind: 'rule', id: RULE });
  expect(gone.result.isError).toBe(true);
});

test('D1: a connection without the admin grant has no Global policy section', async ({ page }) => {
  await connect(page, CONTEXT_KEY, 'Alpha reader');
  await expect(nav(page).getByRole('link', { name: 'Settings', exact: true })).toHaveCount(0);
});
