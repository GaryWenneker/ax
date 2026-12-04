import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page, type Route } from '@playwright/test';

// Every orchestration page at three widths, in its populated, empty, error,
// unavailable and module-off states (SPEC-07 scenarios 9, 10, 14; PLAN-07 rows 10, 11, 16).
// It needs the seeded harness:
//   AX_E2E_SEED_ORCHESTRATION=1 AX_E2E_PLAYWRIGHT_ARGS="e2e/orchestration-views.spec.ts" tools/ax-admin-e2e.sh AX AX_ADMIN
// Screenshots go to docs/specs/agent-orchestration-overhaul/evidence/07/.
test.skip(process.env.AX_E2E_SEEDED !== '1', 'needs AX_E2E_SEED_ORCHESTRATION=1 (the seeded harness)');

const env = (name: string): string => process.env[name] ?? '';
const ALPHA = env('AX_E2E_ALPHA_URL');
const ALPHA_DIR = env('AX_E2E_ALPHA_DIR');
const ADMIN_KEY = env('AX_E2E_ADMIN_KEY');
const AX = env('AX_E2E_AX_BIN');
const TOOL = /\/remote\/tools\/ax_orchestration$/;
const NAME = 'Alpha views';
const SHOTS = path.resolve(process.cwd(), '../../../docs/specs/agent-orchestration-overhaul/evidence/07');

const ax = (...args: string[]) => execFileSync(AX, args, { cwd: ALPHA_DIR, stdio: 'pipe' }).toString();
const actionOf = (route: Route): string => String((route.request().postDataJSON() as { arguments?: { action?: unknown } }).arguments?.action ?? '');
const nav = (page: Page) => page.getByRole('navigation', { name: 'Main navigation' });

const WIDTHS = [
  { name: 'phone', width: 390, height: 844 },
  { name: 'tablet', width: 768, height: 1024 },
  { name: 'desktop', width: 1280, height: 900 },
] as const;

/** Each page, the action its main list reads, and what shows that the seeded data arrived. */
const PAGES: readonly { id: string; route: string; action: string; ready: (page: Page) => ReturnType<Page['locator']>; empty?: { data: unknown; text: string } }[] = [
  { id: 'overview', route: '/#/agents/overview', action: 'overview', ready: (page) => page.locator('[data-field="readiness.module"]') },
  {
    id: 'schedules', route: '/#/agents/schedules', action: 'schedules',
    ready: (page) => page.getByRole('table', { name: 'Schedules' }).getByRole('row').filter({ hasText: 'e2e-nightly' }),
    empty: { data: { schedules: [] }, text: 'No schedules yet.' },
  },
  {
    id: 'workflows', route: '/#/agents/workflows', action: 'workflows',
    ready: (page) => page.getByRole('table', { name: 'Workflow runs' }).getByRole('row').filter({ hasText: 'e2e-release' }),
    empty: { data: { workflows: [] }, text: 'No workflows yet.' },
  },
  {
    id: 'runs', route: '/#/agents/runs', action: 'runs',
    ready: (page) => page.getByRole('table', { name: 'Runs' }).getByRole('row').filter({ hasText: 'completed' }).first(),
    empty: { data: { runs: [] }, text: 'No runs yet.' },
  },
  {
    id: 'events', route: '/#/agents/events', action: 'events',
    ready: (page) => page.getByRole('table', { name: 'Events' }).getByRole('row').filter({ hasText: 'e2e.seeded' }),
    empty: { data: { events: [] }, text: 'No events yet.' },
  },
  { id: 'workers', route: '/#/agents/workers', action: 'workers', ready: (page) => page.locator('[data-field="host"]') },
  {
    id: 'vendors', route: '/#/agents/vendors', action: 'vendors',
    ready: (page) => page.getByRole('table', { name: 'Vendors' }).getByRole('row').nth(1),
    empty: { data: { matrix: { capabilities: [], vendors: [] }, detected: [] }, text: 'No vendor matrix.' },
  },
  { id: 'budgets', route: '/#/agents/budgets', action: 'limits', ready: (page) => page.getByRole('textbox', { name: 'Runs per day' }) },
  {
    id: 'audit', route: '/#/agents/audit', action: 'audit',
    ready: (page) => page.getByRole('table', { name: 'Audit trail' }).getByRole('row').nth(1),
    empty: { data: { entries: [] }, text: 'The audit trail is empty.' },
  },
  { id: 'agent', route: '/#/shared/agents/e2e-writer', action: 'agent', ready: (page) => page.getByRole('heading', { name: 'What it runs with' }) },
];

test.beforeAll(() => {
  fs.mkdirSync(SHOTS, { recursive: true });
});

test.beforeEach(async ({ page }) => {
  // No entrance animations: axe and the size checks measure the page at rest.
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.addInitScript(() => window.localStorage.setItem('ax-admin:mode', 'hardcore'));
});

async function connect(page: Page) {
  await page.goto('/');
  const fresh = page.getByTestId('connect-screen');
  // The top bar, not the navigation: below 860 px the navigation is behind its button.
  await expect(fresh.or(page.getByRole('banner'))).toBeVisible();
  if (await page.getByTestId('active-name').filter({ hasText: NAME }).count()) return;
  if (!(await fresh.isVisible())) {
    await page.getByRole('button', { name: 'Connections' }).click();
    await page.getByRole('dialog', { name: 'Connections' }).getByRole('button', { name: 'Add connection' }).click();
  }
  await page.getByLabel('Address').fill(ALPHA);
  await page.getByRole('textbox', { name: 'API key' }).fill(ADMIN_KEY);
  await page.getByLabel(/^Name/).fill(NAME);
  await page.getByRole('button', { name: (await fresh.isVisible()) ? 'Connect' : 'Save and connect', exact: true }).click();
  const overlay = page.locator('.dialog-overlay');
  await expect(async () => {
    if (await overlay.count()) await page.keyboard.press('Escape');
    await expect(overlay).toHaveCount(0, { timeout: 1_000 });
  }).toPass({ timeout: 10_000 });
  await expect(page.getByTestId('active-name')).toHaveText(NAME);
}

/** The page does not scroll sideways: its width is the viewport's. */
async function noSidewaysScroll(page: Page, label: string) {
  const { scroll, client } = await page.evaluate(() => ({ scroll: document.documentElement.scrollWidth, client: document.documentElement.clientWidth }));
  expect(scroll, `${label}: the page is ${scroll}px wide in a ${client}px viewport`).toBeLessThanOrEqual(client);
}

/** The top bar's page name ends before its tools begin: nothing in it overlaps (axe does not check this). */
async function topBarClear(page: Page, label: string) {
  // The words, not their container: a container can shrink while its text spills out of it.
  const right = await page.locator('.top-crumbs > *').evaluateAll((parts) => Math.max(0, ...parts
    .filter((part) => part.getClientRects().length > 0)
    .map((part) => part.getBoundingClientRect().right)));
  const tools = await page.locator('.top-tools').boundingBox();
  expect(tools !== null && right <= tools.x + 0.5, `${label}: the page name ends at ${right}px, under the tools at ${tools?.x}px`).toBe(true);
}

/** axe finds nothing serious or critical. */
async function axeClean(page: Page, label: string) {
  const result = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa']).analyze();
  const serious = result.violations
    .filter((violation) => violation.impact === 'serious' || violation.impact === 'critical')
    .map((violation) => `${violation.id} (${violation.impact}): ${violation.nodes.slice(0, 3).map((node) => node.target.join(' ')).join(' | ')}`);
  expect(serious, `${label}: axe`).toEqual([]);
}

/** Row buttons say which row they act on: "Open run …", never a bare "Open". */
async function rowButtonsNamed(page: Page, label: string) {
  const bare = await page.locator('main tbody button').evaluateAll((buttons) => buttons
    .map((button) => button.getAttribute('aria-label') ?? button.textContent?.trim() ?? '')
    .filter((name) => !/\s/.test(name.trim())));
  expect(bare, `${label}: row buttons without the row's name`).toEqual([]);
}

for (const size of WIDTHS) {
  test(`populated at ${size.width} px: no sideways scroll, axe clean, row buttons named, screenshots`, async ({ page }) => {
    test.setTimeout(240_000);
    await page.setViewportSize({ width: size.width, height: size.height });
    await connect(page);
    for (const view of PAGES) {
      const label = `${view.id} at ${size.width}`;
      await page.goto(view.route);
      if (view.id === 'agent') await page.getByRole('radiogroup', { name: 'Agent' }).getByRole('radio', { name: 'Run' }).click();
      await expect(view.ready(page), label).toBeVisible({ timeout: 15_000 });
      await expect(page.locator('.skeleton')).toHaveCount(0, { timeout: 15_000 });
      await noSidewaysScroll(page, label);
      await topBarClear(page, label);
      await rowButtonsNamed(page, label);
      await axeClean(page, label);
      await page.screenshot({ path: path.join(SHOTS, `${view.id}-${size.width}.jpg`), fullPage: true, type: 'jpeg', quality: 70 });
    }
  });
}

test('at 390 px a run drawer and the Start form fit the screen and can be used', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await connect(page);
  await page.goto('/#/agents/runs');
  const completed = page.getByRole('table', { name: 'Runs' }).getByRole('row').filter({ hasText: 'completed' }).first();
  await completed.getByRole('button', { name: /^Open run/ }).click();
  const drawer = page.getByRole('dialog');
  await expect(drawer.getByLabel('Output')).toContainText('e2e stand-in runtime: line one');
  const box = await drawer.boundingBox();
  expect(box && box.x >= 0 && box.x + box.width <= 390).toBe(true);
  await noSidewaysScroll(page, 'run drawer at 390');
  await axeClean(page, 'run drawer at 390');
  await page.screenshot({ path: path.join(SHOTS, 'run-drawer-390.jpg'), type: 'jpeg', quality: 70 });
  await page.keyboard.press('Escape');
  await expect(drawer).toHaveCount(0);

  await page.goto('/#/agents/workflows');
  await page.getByRole('button', { name: 'Start e2e-release' }).click();
  const form = page.getByRole('dialog', { name: 'Start e2e-release' });
  const formBox = await form.boundingBox();
  expect(formBox && formBox.x >= 0 && formBox.x + formBox.width <= 390).toBe(true);
  await expect(form.getByRole('textbox', { name: 'Input' })).toBeFocused();
  await expect(form.getByRole('button', { name: 'Start', exact: true })).toBeInViewport();
  await axeClean(page, 'Start form at 390');
  await page.screenshot({ path: path.join(SHOTS, 'start-form-390.jpg'), type: 'jpeg', quality: 70 });
  await form.getByRole('button', { name: 'Cancel' }).click();
});

test('at 390 and 768 px the navigation opens from its button, leads to a page and closes', async ({ page }) => {
  for (const width of [390, 768]) {
    await page.setViewportSize({ width, height: 844 });
    await connect(page);
    await page.goto('/#/agents/overview');
    const menu = page.getByRole('button', { name: 'Navigation' });
    await expect(menu).toHaveAttribute('aria-expanded', 'false');
    await expect(nav(page)).toBeHidden();
    await menu.click();
    await expect(menu).toHaveAttribute('aria-expanded', 'true');
    await expect(nav(page)).toBeVisible();
    await noSidewaysScroll(page, `navigation at ${width}`);
    await axeClean(page, `navigation at ${width}`);
    if (width === 390) await page.screenshot({ path: path.join(SHOTS, 'navigation-390.jpg'), type: 'jpeg', quality: 70 });
    await nav(page).getByRole('link', { name: 'Runs', exact: true }).click();
    await expect(page).toHaveURL(/#\/agents\/runs$/);
    await expect(nav(page)).toBeHidden();
    // Escape closes it and gives the focus back to the button.
    await menu.click();
    await nav(page).getByRole('link', { name: 'Workers', exact: true }).focus();
    await page.keyboard.press('Escape');
    await expect(nav(page)).toBeHidden();
    await expect(menu).toBeFocused();
  }
  await page.setViewportSize({ width: 1280, height: 900 });
  await expect(page.getByRole('button', { name: 'Navigation' })).toBeHidden();
  await expect(nav(page)).toBeVisible();
});

test('each list page has an empty state, never an empty table', async ({ page }) => {
  await connect(page);
  let empty: unknown = null;
  let action = '';
  await page.route(TOOL, async (route) => {
    if (actionOf(route) === action) await route.fulfill({ json: { text: 'empty', structuredContent: empty, isError: false } });
    else await route.continue();
  });
  for (const view of PAGES.filter((entry) => entry.empty)) {
    action = view.action;
    empty = view.empty!.data;
    await page.goto(view.route);
    await expect(page.getByRole('main').getByText(view.empty!.text, { exact: false }).first(), view.id).toBeVisible();
    await expect(page.getByRole('main').getByRole('alert'), view.id).toHaveCount(0);
  }
});

test('each page shows a refused read as an error with the server text and Try again', async ({ page }) => {
  await connect(page);
  let action = '';
  await page.route(TOOL, async (route) => {
    if (actionOf(route) === action) await route.fulfill({ json: { text: `orchestration: e2e refusal of ${action}`, structuredContent: null, isError: true } });
    else await route.continue();
  });
  for (const view of PAGES) {
    action = view.action;
    await page.goto(view.route);
    if (view.id === 'agent') await page.getByRole('radiogroup', { name: 'Agent' }).getByRole('radio', { name: 'Run' }).click();
    const alert = page.getByRole('main').getByRole('alert').filter({ hasText: `e2e refusal of ${action}` }).first();
    await expect(alert, view.id).toBeVisible();
    await expect(page.getByRole('main').getByRole('button', { name: 'Try again' }).first(), view.id).toBeVisible();
    if (view.empty) await expect(page.getByRole('main').getByText(view.empty.text), view.id).toHaveCount(0);
  }
});

test('a page that is open when the module is switched off elsewhere shows the off panel and no actions', async ({ page }) => {
  await connect(page);
  await page.goto('/#/agents/runs');
  await expect(page.getByRole('table', { name: 'Runs' })).toBeVisible();
  ax('settings', 'set', 'orchestration.enabled=false');
  try {
    // The page polls every 5 seconds; its next answer is the module's refusal (SPEC-07 C1).
    const off = page.getByRole('main').getByRole('status').filter({ hasText: 'Orchestration is off' });
    await expect(off).toBeVisible({ timeout: 20_000 });
    await expect(page.getByRole('table', { name: 'Runs' })).toHaveCount(0);
    await expect(page.getByRole('main').getByRole('button', { name: /^(Cancel|Approve|Retry|Open)/ })).toHaveCount(0);
    await expect(page.getByRole('main').getByRole('alert')).toHaveCount(0);
    // Review 2: the panel says why, not the list's summary, and no "service does not run" line beside it.
    await expect(off).not.toContainText(/\d+ runs/);
    await expect(off).toContainText('Agent orchestration is off on this machine. Turn it on');
    // The line follows the list's own answer, so it is gone as the panel appears.
    expect(await page.getByRole('main').getByText(/orchestration service does not run/).count()).toBe(0);
    await page.screenshot({ path: path.join(SHOTS, 'module-off-open-page-1280.jpg'), type: 'jpeg', quality: 70 });
  } finally {
    ax('settings', 'set', 'orchestration.enabled=true');
  }
});

test('review 2: an agent Run tab that is open when the module is switched off elsewhere shows the off panel and no Run', async ({ page }) => {
  await connect(page);
  await page.goto('/#/shared/agents/e2e-writer');
  await page.getByRole('radiogroup', { name: 'Agent' }).getByRole('radio', { name: 'Run' }).click();
  await expect(page.getByRole('button', { name: 'Run e2e-writer' })).toBeVisible();
  // Review 3: an open editor keeps its draft when the module goes off.
  await page.getByRole('button', { name: 'Edit run settings' }).click();
  const source = page.getByRole('textbox', { name: 'Definition' });
  await expect(source).toHaveValue(/"id": "e2e-writer"/);
  await source.fill(`${await source.inputValue()} `);
  const draft = await source.inputValue();
  ax('settings', 'set', 'orchestration.enabled=false');
  try {
    // The tab refreshes every 10 seconds.
    // The reason comes from the marked `agent` read, not from the page's own module state.
    const off = page.getByRole('main').getByRole('status').filter({ hasText: 'Turn it on under Settings' });
    await expect(off).toContainText('Agent orchestration is off on this machine.', { timeout: 25_000 });
    await expect(off).not.toContainText('has no runs or schedules');
    await expect(page.getByRole('button', { name: 'Run e2e-writer' })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Edit run settings' })).toHaveCount(0);
    await expect(page.getByLabel('Output')).toHaveCount(0);
    // Review 4: the draft stays, but nothing can be saved while off, and it says so.
    await expect(source).toHaveValue(draft);
    await expect(page.getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
    await expect(page.getByRole('main').getByText('The draft is kept here; it can be saved once the module is on again.')).toBeVisible();
    await page.getByRole('button', { name: 'Close', exact: true }).click();
    await expect(source).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Edit run settings' })).toHaveCount(0);
  } finally {
    ax('settings', 'set', 'orchestration.enabled=true');
  }
});

test('review 4: a draft open in Edit run settings is kept when the module is switched off in this window', async ({ page }) => {
  await connect(page);
  await page.goto('/#/shared/agents/e2e-writer');
  await page.getByRole('radiogroup', { name: 'Agent' }).getByRole('radio', { name: 'Run' }).click();
  await page.getByRole('button', { name: 'Edit run settings' }).click();
  const source = page.getByRole('textbox', { name: 'Definition' });
  // The editor takes the focus where it opens.
  await expect(source).toBeFocused();
  await source.fill(`${await source.inputValue()} `);
  const draft = await source.inputValue();
  try {
    await page.goto('/#/system/settings');
    await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Optional modules' }).click();
    await page.locator('[data-setting="orchestration.enabled"]').getByRole('switch', { name: 'Agent orchestration' }).click();
    await page.getByRole('region', { name: 'Unsaved changes' }).getByRole('button', { name: 'Save changes' }).click();
    await page.getByRole('dialog', { name: /Switch Agent orchestration off/ }).getByRole('button', { name: 'Switch off' }).click();
    await expect(page.getByTestId('module-orchestration')).toContainText('Agent orchestration is off');
    await page.goto('/#/shared/agents/e2e-writer');
    await expect(source).toHaveValue(draft);
    await expect(page.getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
  } finally {
    ax('settings', 'set', 'orchestration.enabled=true');
  }
});

test('review 5: an editor kept above another tab sees the module go off elsewhere and disables Save', async ({ page }) => {
  await connect(page);
  await page.goto('/#/shared/agents/e2e-writer');
  const tabs = page.getByRole('radiogroup', { name: 'Agent' });
  await tabs.getByRole('radio', { name: 'Run' }).click();
  await page.getByRole('button', { name: 'Edit run settings' }).click();
  await expect(page.getByRole('textbox', { name: 'Definition' })).toBeVisible();
  await tabs.getByRole('radio', { name: 'Schedules' }).click();
  ax('settings', 'set', 'orchestration.enabled=false');
  try {
    // The editor refreshes its own read (every 10 seconds); the Run tab is not mounted.
    await expect(page.getByRole('button', { name: 'Save', exact: true })).toBeDisabled({ timeout: 25_000 });
    await expect(page.getByRole('main').getByText('The draft is kept here; it can be saved once the module is on again.')).toBeVisible();
  } finally {
    ax('settings', 'set', 'orchestration.enabled=true');
  }
});

test('review 5: a refused refresh keeps the draft, Save and Close, and says what failed', async ({ page }) => {
  await connect(page);
  await page.goto('/#/shared/agents/e2e-writer');
  await page.getByRole('radiogroup', { name: 'Agent' }).getByRole('radio', { name: 'Run' }).click();
  await page.getByRole('button', { name: 'Edit run settings' }).click();
  const source = page.getByRole('textbox', { name: 'Definition' });
  await source.fill(`${await source.inputValue()} `);
  const draft = await source.inputValue();
  await page.route(TOOL, async (route) => {
    if (actionOf(route) === 'agent') await route.fulfill({ json: { text: 'orchestration: e2e refusal of the agent read', structuredContent: null, isError: true } });
    else await route.continue();
  });
  // The editor's own line, not the Run tab's error panel below it.
  await expect(page.getByRole('alert').filter({ hasText: 'could not be read again' }).filter({ hasText: 'The draft is kept' })).toContainText('e2e refusal of the agent read', { timeout: 25_000 });
  await expect(source).toHaveValue(draft);
  await expect(page.getByRole('button', { name: 'Save', exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Close', exact: true })).toBeVisible();
});

test('review 6: while the module is off a failed refresh does not enable Save', async ({ page }) => {
  await connect(page);
  await page.goto('/#/shared/agents/e2e-writer');
  await page.getByRole('radiogroup', { name: 'Agent' }).getByRole('radio', { name: 'Run' }).click();
  await page.getByRole('button', { name: 'Edit run settings' }).click();
  const save = page.getByRole('button', { name: 'Save', exact: true });
  ax('settings', 'set', 'orchestration.enabled=false');
  try {
    await expect(save).toBeDisabled({ timeout: 25_000 });
    await page.route(TOOL, async (route) => {
      if (actionOf(route) === 'agent') await route.fulfill({ json: { text: 'orchestration: e2e refusal of the agent read', structuredContent: null, isError: true } });
      else await route.continue();
    });
    await expect(page.getByRole('alert').filter({ hasText: 'could not be read again' })).toBeVisible({ timeout: 25_000 });
    await expect(save).toBeDisabled();
    await expect(page.getByRole('main').getByText('The draft is kept here; it can be saved once the module is on again.')).toBeVisible();
  } finally {
    ax('settings', 'set', 'orchestration.enabled=true');
  }
});

test('review 10: a schedule editor open when the module is switched off elsewhere disables Save and says why', async ({ page }) => {
  await connect(page);
  await page.goto('/#/agents/schedules');
  await page.getByRole('button', { name: 'Edit e2e-nightly' }).click();
  await page.getByRole('button', { name: 'Check and preview' }).click();
  const save = page.getByRole('button', { name: 'Save', exact: true });
  await expect(save).toBeEnabled();
  ax('settings', 'set', 'orchestration.enabled=false');
  try {
    await expect(save).toBeDisabled({ timeout: 25_000 });
    const note = page.getByRole('main').getByText('The draft is kept here; it can be saved once the module is on again.');
    await expect(note).toBeVisible();
    // Said above Save, where the person looks before saving.
    expect((await note.boundingBox())!.y).toBeLessThan((await save.boundingBox())!.y);
    await expect(page.getByRole('button', { name: 'Close', exact: true })).toBeVisible();
  } finally {
    ax('settings', 'set', 'orchestration.enabled=true');
  }
});

test('review 10: a workflow editor open when the module is switched off elsewhere disables Save and says why', async ({ page }) => {
  await connect(page);
  await page.goto('/#/agents/workflows');
  await page.getByRole('button', { name: 'Edit e2e-release' }).click();
  const save = page.getByRole('button', { name: 'Save', exact: true });
  await expect(save).toBeEnabled();
  ax('settings', 'set', 'orchestration.enabled=false');
  try {
    await expect(save).toBeDisabled({ timeout: 25_000 });
    const note = page.getByRole('main').getByText('The draft is kept here; it can be saved once the module is on again.');
    await expect(note).toBeVisible();
    expect((await note.boundingBox())!.y).toBeLessThan((await save.boundingBox())!.y);
  } finally {
    ax('settings', 'set', 'orchestration.enabled=true');
  }
});

test('review 11: a new agent from a template sees the module go off elsewhere and disables Save and Install', async ({ page }) => {
  await connect(page);
  await page.goto('/#/shared/agents');
  await page.getByRole('button', { name: 'From a template' }).click();
  const drawer = page.getByRole('dialog', { name: 'New agent from a template or a definition' });
  const save = drawer.getByRole('button', { name: 'Save', exact: true });
  await expect(save).toBeEnabled();
  await expect(drawer.getByRole('button', { name: /^Install / }).first()).toBeEnabled();
  ax('settings', 'set', 'orchestration.enabled=false');
  try {
    await expect(save).toBeDisabled({ timeout: 25_000 });
    await expect(drawer.getByRole('button', { name: /^Install / }).first()).toBeDisabled();
    await expect(drawer.getByText('Orchestration is off. The draft is kept here; it can be saved once the module is on again.')).toBeVisible();
  } finally {
    ax('settings', 'set', 'orchestration.enabled=true');
  }
});

test('review 11: a new schedule whose refresh fails after the module went off says the state is the last one read', async ({ page }) => {
  await connect(page);
  await page.goto('/#/agents/schedules');
  await page.getByRole('button', { name: 'New schedule' }).click();
  const note = page.getByRole('main').getByText(/The draft is kept here; it can be saved once the module is on again/);
  ax('settings', 'set', 'orchestration.enabled=false');
  try {
    await expect(note).toContainText('Orchestration is off.', { timeout: 25_000 });
    await page.route(TOOL, async (route) => {
      if (actionOf(route) === 'schedules') await route.fulfill({ json: { text: 'orchestration: e2e refusal of the schedules', structuredContent: null, isError: true } });
      else await route.continue();
    });
  } finally {
    ax('settings', 'set', 'orchestration.enabled=true');
  }
  // The read fails from now on: that is said, and the off state is said as the last one read.
  await expect(page.getByRole('alert').filter({ hasText: 'could not be read again' })).toContainText('e2e refusal of the schedules', { timeout: 25_000 });
  await expect(note).toContainText('Orchestration was off at the last good read.');
});

test('review 13: an open run settings draft stays when the Definition tab is opened and closed', async ({ page }) => {
  await connect(page);
  await page.goto('/#/shared/agents/e2e-writer');
  const tabs = page.getByRole('radiogroup', { name: 'Agent' });
  await tabs.getByRole('radio', { name: 'Run' }).click();
  await page.getByRole('button', { name: 'Edit run settings' }).click();
  const source = page.getByRole('textbox', { name: 'Definition' });
  await source.fill(`${await source.inputValue()} `);
  const draft = await source.inputValue();
  await tabs.getByRole('radio', { name: 'Definition' }).click();
  await tabs.getByRole('radio', { name: 'Run' }).click();
  await expect(source).toHaveValue(draft);
});

test('with the module off no orchestration route or navigation entry is left', async ({ page }) => {
  ax('settings', 'set', 'orchestration.enabled=false');
  try {
    await connect(page);
    await page.goto('/#/overview');
    await expect(nav(page)).toBeVisible();
    for (const name of ['Schedules', 'Workflows', 'Runs', 'Events', 'Workers', 'Vendors', 'Budgets', 'Audit trail']) {
      await expect(nav(page).getByRole('link', { name, exact: true }), name).toHaveCount(0);
    }
    for (const view of PAGES.filter((entry) => entry.id !== 'agent')) {
      await page.goto(view.route);
      // A hidden page's address opens the first page instead, and none of the module's views.
      await expect(page.getByRole('heading', { name: 'Between the agent, the codebase and the organisation.', level: 1 }), view.id).toBeVisible();
      await expect(page.locator('[data-field="readiness.module"], [data-field="host"]'), view.id).toHaveCount(0);
      await expect(page.getByRole('table'), view.id).toHaveCount(0);
    }
    // The policy Agents page stays; its run tabs say the module is off.
    await page.goto('/#/shared/agents/e2e-writer');
    await page.getByRole('radiogroup', { name: 'Agent' }).getByRole('radio', { name: 'Run' }).click();
    await expect(page.getByRole('status').filter({ hasText: 'Orchestration is off' })).toBeVisible();
    await page.screenshot({ path: path.join(SHOTS, 'module-off-agent-1280.jpg'), type: 'jpeg', quality: 70 });
  } finally {
    ax('settings', 'set', 'orchestration.enabled=true');
  }
});

// Last: it stops the remote server.
test('with the server stopped a page says the environment cannot be reached, naming the connection', async ({ page }) => {
  await connect(page);
  await page.goto('/#/agents/runs');
  await expect(page.getByRole('table', { name: 'Runs' })).toBeVisible();
  const config = env('AX_E2E_REMOTE_CONFIG');
  execFileSync('pkill', ['-f', `mcp remote serve --config ${config}`]);
  // The page's next read fails: its view says so, with the connection's name, not an empty list.
  const view = page.getByRole('main').getByRole('alert').filter({ hasText: `${NAME} could not be reached for the runs` });
  await expect(view).toBeVisible({ timeout: 30_000 });
  await expect(page.getByRole('main').getByText('No runs yet.')).toHaveCount(0);
  await page.screenshot({ path: path.join(SHOTS, 'unavailable-runs-1280.jpg'), type: 'jpeg', quality: 70 });
  // A fresh load cannot connect at all: the shell says which environment is unavailable.
  await page.reload();
  const shell = page.getByRole('alert').filter({ hasText: `${NAME} is unavailable.` });
  await expect(shell).toBeVisible({ timeout: 20_000 });
  await expect(shell).toContainText('could not be reached');
  await expect(page.getByRole('button', { name: 'Try again' })).toBeVisible();
  await page.screenshot({ path: path.join(SHOTS, 'unavailable-1280.jpg'), type: 'jpeg', quality: 70 });
});
