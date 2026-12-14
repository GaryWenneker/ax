import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import { openAxDb } from './axDb';
import { expect, test, type Page, type Request, type Route } from '@playwright/test';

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
    empty: { data: { schedules: [] }, text: 'No schedules yet' },
  },
  {
    id: 'workflows', route: '/#/agents/workflows', action: 'workflows',
    ready: (page) => page.getByRole('table', { name: 'Workflow runs' }).getByRole('row').filter({ hasText: 'e2e-release' }),
    empty: { data: { workflows: [] }, text: 'No workflows yet' },
  },
  {
    id: 'runs', route: '/#/agents/runs', action: 'runs',
    ready: (page) => page.getByRole('table', { name: 'Runs' }).getByRole('row').filter({ hasText: 'completed' }).first(),
    empty: { data: { runs: [] }, text: 'No runs yet' },
  },
  {
    id: 'events', route: '/#/agents/events', action: 'events',
    ready: (page) => page.getByRole('table', { name: 'Events' }).getByRole('row').filter({ hasText: 'custom.e2e-seeded' }),
    empty: { data: { events: [] }, text: 'No events yet' },
  },
  { id: 'workers', route: '/#/agents/workers', action: 'workers', ready: (page) => page.locator('[data-field="host"]') },
  {
    id: 'vendors', route: '/#/agents/vendors', action: 'vendors',
    ready: (page) => page.getByRole('table', { name: 'Vendors' }).getByRole('row').nth(1),
    empty: { data: { matrix: { capabilities: [], vendors: [] }, detected: [] }, text: 'No vendor matrix' },
  },
  { id: 'budgets', route: '/#/agents/budgets', action: 'limits', ready: (page) => page.getByRole('button', { name: 'Add a limit' }) },
  {
    id: 'audit', route: '/#/agents/audit', action: 'audit',
    ready: (page) => page.getByRole('table', { name: 'Audit trail' }).getByRole('row').nth(1),
    empty: { data: { entries: [] }, text: 'Nothing recorded yet' },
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

async function connect(page: Page, key = ADMIN_KEY, name = NAME) {
  await page.goto('/');
  const fresh = page.getByTestId('connect-screen');
  // The top bar, not the navigation: below 860 px the navigation is behind its button.
  await expect(fresh.or(page.getByRole('banner'))).toBeVisible();
  if (await page.getByTestId('active-name').filter({ hasText: new RegExp(`^${name}$`) }).count()) return;
  if (!(await fresh.isVisible())) {
    await page.getByRole('button', { name: 'Connections', exact: true }).click();
    await page.getByRole('dialog', { name: 'Connections' }).getByRole('button', { name: 'Add connection' }).click();
  }
  await page.getByLabel('Address').fill(ALPHA);
  await page.getByRole('textbox', { name: 'API key' }).fill(key);
  await page.getByLabel(/^Name/).fill(name);
  await page.getByRole('button', { name: (await fresh.isVisible()) ? 'Connect' : 'Save and connect', exact: true }).click();
  // Escape closes the Connections list only once the save has landed: pressed while "Save and connect" still
  // checks the address, it closed the form and the header was read before the save switched the environment
  // (the flake "08 scenario 12", fix batch 11). The header names the connection once the save is done.
  await expect(page.getByTestId('active-name')).toHaveText(name, { timeout: 20_000 });
  const overlay = page.locator('.dialog-overlay');
  await expect(async () => {
    if (await overlay.count()) await page.keyboard.press('Escape');
    await expect(overlay).toHaveCount(0, { timeout: 1_000 });
  }).toPass({ timeout: 10_000 });
  await expect(page.getByTestId('active-name')).toHaveText(name);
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
  ax('settings', 'set', 'orchestration.enabled=false');
  try {
    // The tab refreshes every 10 seconds.
    // The reason comes from the marked `agent` read, not from the page's own module state.
    const off = page.getByRole('main').getByRole('status').filter({ hasText: 'Turn it on under Settings' });
    await expect(off).toContainText('Agent orchestration is off on this machine.', { timeout: 25_000 });
    await expect(off).not.toContainText('has no runs or schedules');
    await expect(page.getByRole('button', { name: 'Run e2e-writer' })).toHaveCount(0);
    await expect(page.getByLabel('Output')).toHaveCount(0);
  } finally {
    ax('settings', 'set', 'orchestration.enabled=true');
  }
});

/** The agent's policy file, as the editor saved it. */
const agentFile = (id: string) => fs.readFileSync(path.join(ALPHA_DIR, '.agents', 'agents', `${id}.md`), 'utf8');

/** Opens the structured editor of a project agent from its Definition tab. */
async function openEditor(page: Page, id: string) {
  await page.goto(`/#/shared/agents/${id}`);
  await page.locator('.page-frame:not([hidden]) .detail-card').getByRole('button', { name: 'Edit', exact: true }).click();
  const editor = page.getByRole('dialog', { name: `Edit ${id}` });
  // The agent is read in full before the form is shown.
  await expect(editor.getByRole('navigation', { name: 'Sections' })).toBeVisible();
  return editor;
}

/** The checkbox of one item in a context picker (SPEC-08 U3). */
const pick = (editor: ReturnType<Page['getByRole']>, picker: string, id: string) =>
  editor.getByRole('group', { name: picker, exact: true }).getByRole('checkbox', { name: new RegExp(`^${id.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}(\\s|$)`) });

const sectionOf = (editor: ReturnType<Page['getByRole']>, title: string) => editor.getByRole('navigation', { name: 'Sections' }).getByRole('button', { name: title, exact: true });

// SPEC-08 scenario 1: each section edits its fields and saves; reopening shows the saved values.
test('08 scenario 1: each section of the agent editor edits its fields, saves, and shows them when opened again', async ({ page }) => {
  fs.writeFileSync(path.join(ALPHA_DIR, 'e2e-sections.yaml'), 'id: e2e-sections\nname: e2e-sections\ndescription: Edited section by section\n');
  ax('agent', 'create', 'e2e-sections.yaml');
  // The server refuses a name that does not exist, so real ones are picked: the same read the pickers use.
  const options = JSON.parse(ax('agent', 'context-options', '--json')) as { skills: { name: string }[]; rules: { id: string }[]; specs: { id: string }[]; plans: { id: string }[] };
  const [skill, rule, spec, plan] = [options.skills[0]?.name, options.rules[0]?.id, options.specs[0]?.id, options.plans[0]?.id];
  expect([skill, rule, spec, plan].every(Boolean), JSON.stringify(options)).toBe(true);
  await connect(page);
  let editor = await openEditor(page, 'e2e-sections');
  // [section, edit, check after reopening]
  const steps: [string, () => Promise<void>, () => Promise<void>][] = [
    ['General', async () => {
      await editor.getByLabel(/^Display name/).fill('Sections story');
      await editor.getByLabel(/^Tags/).fill('e2e, sections');
      await editor.getByLabel(/^Owner/).fill('e2e-team');
    }, async () => {
      await expect(editor.getByLabel(/^Display name/)).toHaveValue('Sections story');
      await expect(editor.getByLabel(/^Tags/).locator('xpath=ancestor::*[@data-tag-input][1]')).toHaveAttribute('data-tags', 'e2e, sections');
      await expect(editor.getByLabel(/^Owner/)).toHaveValue('e2e-team');
    }],
    ['Instructions', async () => {
      await editor.getByRole('textbox', { name: /^Instructions/ }).fill('You edit every section.');
    }, async () => {
      await expect(editor.getByRole('textbox', { name: /^Instructions/ })).toHaveValue('You edit every section.');
    }],
    ['Context', async () => {
      await editor.getByLabel(/^Context tokens/).fill('4000');
      await editor.getByRole('switch', { name: 'Add what the task text matches' }).click();
      await editor.getByRole('checkbox', { name: 'This project' }).check();
    }, async () => {
      await expect(editor.getByLabel(/^Context tokens/)).toHaveValue('4000');
      await expect(editor.getByRole('switch', { name: 'Add what the task text matches' })).toBeChecked();
      await expect(editor.getByRole('checkbox', { name: 'This project' })).toBeChecked();
    }],
    ['Skills and rules', async () => {
      await pick(editor, 'Skills', skill!).check();
      await pick(editor, 'Rules', rule!).check();
    }, async () => {
      await expect(pick(editor, 'Skills', skill!)).toBeChecked();
      await expect(pick(editor, 'Rules', rule!)).toBeChecked();
    }],
    ['Specifications and plans', async () => {
      await pick(editor, 'Specs', spec!).check();
      await pick(editor, 'Plans', plan!).check();
    }, async () => {
      await expect(pick(editor, 'Specs', spec!)).toBeChecked();
      await expect(pick(editor, 'Plans', plan!)).toBeChecked();
    }],
    ['Vendor and model', async () => {
      await editor.getByLabel('Vendor', { exact: true }).selectOption('claude');
      await editor.getByLabel(/^Model/).fill('e2e-model');
      await editor.getByLabel(/^Fallbacks/).fill('codex:e2e-fallback');
    }, async () => {
      await expect(editor.getByLabel('Vendor', { exact: true })).toHaveValue('claude');
      await expect(editor.getByLabel(/^Model/)).toHaveValue('e2e-model');
      await expect(editor.getByLabel(/^Fallbacks/).locator('xpath=ancestor::*[@data-tag-input][1]')).toHaveAttribute('data-tags', 'codex:e2e-fallback');
    }],
    ['Permissions', async () => {
      await editor.getByLabel('Files').selectOption('write');
      await editor.getByLabel('Network').selectOption('allowlist');
      await editor.getByLabel(/^Hosts/).fill('example.org');
      await editor.getByLabel('Git commit').selectOption('on');
      await editor.getByLabel(/^Allowed tools/).fill('Read, Grep');
    }, async () => {
      await expect(editor.getByLabel('Files')).toHaveValue('write');
      await expect(editor.getByLabel(/^Hosts/).locator('xpath=ancestor::*[@data-tag-input][1]')).toHaveAttribute('data-tags', 'example.org');
      await expect(editor.getByLabel('Git commit')).toHaveValue('on');
      await expect(editor.getByLabel(/^Allowed tools/).locator('xpath=ancestor::*[@data-tag-input][1]')).toHaveAttribute('data-tags', 'Read, Grep');
    }],
    ['Execution', async () => {
      await editor.getByLabel('Needs approval before it runs').selectOption('off');
      await editor.getByLabel(/^Timeout/).fill('900');
      await editor.getByLabel(/^Retries/).fill('1');
    }, async () => {
      await expect(editor.getByLabel('Needs approval before it runs')).toHaveValue('off');
      await expect(editor.getByLabel(/^Timeout/)).toHaveValue('900');
      await expect(editor.getByLabel(/^Retries/)).toHaveValue('1');
    }],
    ['Scheduling', async () => {
      await expect(editor.getByText('No schedule runs this agent.', { exact: true })).toBeVisible();
    }, async () => {
      await expect(editor.getByText('No schedule runs this agent.', { exact: true })).toBeVisible();
    }],
    ['Budget', async () => {
      await editor.getByLabel(/^Max cost per run/).fill('0.5');
      await editor.getByLabel(/^Max turns/).fill('12');
    }, async () => {
      await expect(editor.getByLabel(/^Max cost per run/)).toHaveValue('0.5');
      await expect(editor.getByLabel(/^Max turns/)).toHaveValue('12');
    }],
    ['Version history', async () => {
      await expect(editor.getByRole('rowheader', { name: 'v1 (stored now)' })).toBeVisible();
    }, async () => {
      await expect(editor.getByRole('rowheader', { name: 'v2 (stored now)' })).toBeVisible();
      await expect(editor.getByRole('rowheader', { name: 'v1', exact: true })).toBeVisible();
    }],
    ['Advanced', async () => {
      await editor.getByLabel('skills: with the parent\'s list').selectOption('append');
    }, async () => {
      await expect(editor.getByLabel('skills: with the parent\'s list')).toHaveValue('append');
    }],
  ];
  for (const [title, edit] of steps) {
    await sectionOf(editor, title).click();
    await expect(sectionOf(editor, title)).toHaveAttribute('aria-current', 'true');
    await expect(editor.getByRole('heading', { name: title, level: 3 })).toBeVisible();
    await edit();
  }
  await editor.getByRole('button', { name: 'Save', exact: true }).click();
  const saved = page.getByText('e2e-sections is saved.');
  // A refusal is named in the failure, not only a missing message.
  await expect(saved.or(editor.getByRole('alert'))).toBeVisible();
  expect(await editor.getByRole('alert').allTextContents()).toEqual([]);
  await expect(saved).toBeVisible();
  await expect(editor).toHaveCount(0);
  const file = agentFile('e2e-sections');
  for (const text of ['displayName: Sections story', 'owner: e2e-team', 'maxTokens: 4000', 'matching: true', skill!, rule!, spec!, plan!, 'vendor: claude', 'model: e2e-model', 'e2e-fallback', 'filesystem: write', 'example.org', 'gitCommit: true', 'requiresApproval: false', 'timeoutSecs: 900', 'maxCostUsd: 0.5', 'maxTurns: 12', 'skills: append', 'You edit every section.']) {
    expect(file, text).toContain(text);
  }
  editor = await openEditor(page, 'e2e-sections');
  for (const [title, , check] of steps) {
    await sectionOf(editor, title).click();
    await check();
  }
});

// SPEC-08 U6: a new agent starts restrictive; nothing has to be typed to get that.
test('08 U6: a new agent starts with approval, a timeout, 20 turns, read-only files, no network, git and deploy off', async ({ page }) => {
  await connect(page);
  await page.goto('/#/shared/agents');
  await page.getByRole('button', { name: 'New agent' }).click();
  const editor = page.getByRole('dialog', { name: 'New agent' });
  await sectionOf(editor, 'Permissions').click();
  await expect(editor.getByLabel('Files')).toHaveValue('read');
  await expect(editor.getByLabel('Network')).toHaveValue('none');
  for (const flag of ['Git commit', 'Git push', 'Deploy']) await expect(editor.getByLabel(flag, { exact: true })).toHaveValue('off');
  await expect(editor.getByLabel(/^Allowed tools/).locator('xpath=ancestor::*[@data-tag-input][1]')).toHaveAttribute('data-tags', '');
  await expect(editor.getByText('empty: all tools of the runtime')).toBeVisible();
  await sectionOf(editor, 'Execution').click();
  await expect(editor.getByLabel('Needs approval before it runs')).toHaveValue('on');
  await expect(editor.getByLabel(/^Timeout/)).toHaveValue('1800');
  await sectionOf(editor, 'Budget').click();
  await expect(editor.getByLabel(/^Max turns/)).toHaveValue('20');
  await sectionOf(editor, 'Context').click();
  await expect(editor.getByRole('switch', { name: 'Add what the task text matches' })).not.toBeChecked();
  // Save says what is missing.
  await expect(editor.getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
  await expect(editor.getByRole('status').filter({ hasText: 'A name of a-z, 0-9 and - is needed' })).toBeVisible();
});

// SPEC-08 scenario 7 and U8: source mode keeps keys ax does not know; a nested one is refused at save.
test('08 scenario 7: source mode keeps an unknown key, a parse error names its line, and an unknown key in permissions is refused by name', async ({ page }) => {
  fs.writeFileSync(path.join(ALPHA_DIR, 'e2e-source.yaml'), 'id: e2e-source\nname: e2e-source\ndescription: Edited as source\npermissions: { filesystem: read }\n');
  ax('agent', 'create', 'e2e-source.yaml');
  await connect(page);
  const editor = await openEditor(page, 'e2e-source');
  const modes = editor.getByRole('radiogroup', { name: 'Edit as' });
  await modes.getByRole('radio', { name: 'Source' }).click();
  const source = editor.getByRole('textbox', { name: /^Frontmatter/ });
  await expect(source).toHaveValue(/name: e2e-source/);
  const yaml = await source.inputValue();
  // A key written twice does not read: the line is named, Save is blocked, the text stays.
  await source.fill(`${yaml}name: twice\n`);
  const line = yaml.split('\n').length;
  await expect(editor.getByRole('alert').filter({ hasText: `Line ${line}:` })).toBeVisible();
  await expect(editor.getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
  await modes.getByRole('radio', { name: 'Form' }).click();
  await expect(source).toBeVisible();
  // A key ax does not know is kept, through the form and back.
  await source.fill(`x-team: blue\n${yaml}`);
  await modes.getByRole('radio', { name: 'Form' }).click();
  await expect(editor.getByText('Kept as written:')).toContainText('x-team');
  await sectionOf(editor, 'General').click();
  await editor.getByLabel(/^Description/).fill('Edited as source, then as a form');
  await modes.getByRole('radio', { name: 'Source' }).click();
  await expect(source).toHaveValue(/^x-team: blue\n/);
  await editor.getByRole('radiogroup', { name: 'Source format' }).getByRole('radio', { name: 'JSON' }).click();
  await expect(source).toHaveValue(/^\{\n {2}"x-team": "blue",/);
  // An unknown key inside permissions is refused by the server, with its name; the draft stays.
  const json = JSON.parse(await source.inputValue()) as Record<string, Record<string, unknown>>;
  json.permissions = { ...json.permissions, colour: 'red' };
  await source.fill(JSON.stringify(json, null, 2));
  await editor.getByRole('button', { name: 'Save', exact: true }).click();
  const refused = editor.getByRole('alert').filter({ hasText: 'The change was refused' });
  await expect(refused).toContainText('colour');
  await expect(source).toHaveValue(/"colour": "red"/);
  delete json.permissions!.colour;
  await source.fill(JSON.stringify(json, null, 2));
  await editor.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText('e2e-source is saved.')).toBeVisible();
  const file = agentFile('e2e-source');
  expect(file).toContain('x-team: blue');
  expect(file).toContain('Edited as source, then as a form');
  expect(file).not.toContain('colour');
});

// Review 08-1: the Preview section is left, with its button, when the module goes off elsewhere,
// and no orchestration call is made from the editor after that.
test('review 08-1: an editor on Preview goes back to General when the module goes off, and previews nothing', async ({ page }) => {
  await connect(page);
  const editor = await openEditor(page, 'e2e-reviewer');
  await sectionOf(editor, 'Preview').click();
  await expect(editor.getByRole('button', { name: 'Preview the draft' })).toBeVisible();
  const calls: string[] = [];
  ax('settings', 'set', 'orchestration.enabled=false');
  try {
    await expect(editor.getByRole('note').filter({ hasText: 'Agent orchestration is off' }).first()).toBeVisible({ timeout: 25_000 });
    page.on('request', (request) => {
      if (TOOL.test(request.url())) calls.push(String((request.postDataJSON() as { arguments?: { action?: unknown } } | null)?.arguments?.action ?? ''));
    });
    await expect(sectionOf(editor, 'Preview')).toHaveCount(0);
    await expect(editor.getByRole('button', { name: /^Preview (the draft|again)$/ })).toHaveCount(0);
    await expect(editor.getByRole('region', { name: 'General' })).toBeVisible();
    // Only the module read goes on; no preview, readiness or picker call.
    await page.waitForTimeout(1_500);
    expect(calls.filter((action) => action !== 'module')).toEqual([]);
  } finally {
    ax('settings', 'set', 'orchestration.enabled=true');
  }
});

// Review 08-2 finding 3: each dialog took Escape for itself, and the editor's listener ran first,
// so Escape in a nested confirm or in a picker search closed the editor with its draft.
test('review 08-2: Escape closes only the topmost dialog, clears a picker search, and an edited editor asks before it discards', async ({ page }) => {
  fs.writeFileSync(path.join(ALPHA_DIR, 'e2e-escape.yaml'), 'id: e2e-escape\nname: e2e-escape\ndescription: First words\n');
  ax('agent', 'create', 'e2e-escape.yaml');
  fs.writeFileSync(path.join(ALPHA_DIR, 'e2e-escape.yaml'), 'id: e2e-escape\nname: e2e-escape\ndescription: Second words\n');
  ax('agent', 'update', 'e2e-escape', path.join(ALPHA_DIR, 'e2e-escape.yaml'));
  await connect(page);
  const editor = await openEditor(page, 'e2e-escape');
  // A nested confirm: Escape closes it, not the editor under it.
  await sectionOf(editor, 'Version history').click();
  await editor.getByRole('button', { name: 'Restore v1' }).click();
  const restore = page.getByRole('dialog', { name: 'Restore v1 of e2e-escape?' });
  await expect(restore).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(restore).toHaveCount(0);
  await expect(editor).toBeVisible();
  // A picker search: Escape clears it, the editor stays.
  await sectionOf(editor, 'Skills and rules').click();
  const search = editor.getByRole('searchbox', { name: 'Search skills' });
  await search.fill('zz');
  await page.keyboard.press('Escape');
  await expect(search).toHaveValue('');
  await expect(editor).toBeVisible();
  // A changed draft: Escape, the backdrop, Cancel and the close button each ask first.
  await sectionOf(editor, 'General').click();
  await editor.getByLabel(/^Description/).fill('Not saved words');
  const discard = page.getByRole('dialog', { name: 'Discard unsaved changes?' });
  await page.keyboard.press('Escape');
  await expect(discard).toBeVisible();
  // Escape on the question closes the question only.
  await page.keyboard.press('Escape');
  await expect(discard).toHaveCount(0);
  await expect(editor.getByLabel(/^Description/)).toHaveValue('Not saved words');
  await page.mouse.click(4, 400);
  await expect(discard).toBeVisible();
  await discard.getByRole('button', { name: 'Keep editing' }).click();
  await editor.getByRole('button', { name: 'Close', exact: true }).click();
  await expect(discard).toBeVisible();
  await discard.getByRole('button', { name: 'Keep editing' }).click();
  await editor.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(discard).toBeVisible();
  await discard.getByRole('button', { name: 'Discard' }).click();
  await expect(editor).toHaveCount(0);
  expect(agentFile('e2e-escape')).toContain('Second words');
  // An editor without changes closes on Escape without a question.
  const again = await openEditor(page, 'e2e-escape');
  await page.keyboard.press('Escape');
  await expect(again).toHaveCount(0);
  await expect(discard).toHaveCount(0);
});

// Review 08-2 finding 4: the hosts were written back on each key, so a comma was dropped.
test('review 08-2: the network Hosts field takes a second host after a comma', async ({ page }) => {
  await connect(page);
  const editor = await openEditor(page, 'e2e-reviewer');
  await sectionOf(editor, 'Permissions').click();
  await editor.getByLabel('Network').selectOption('allowlist');
  const hosts = editor.getByLabel(/^Hosts/);
  await hosts.fill('');
  await hosts.pressSequentially('example.org, example.com');
  await expect(hosts.locator('xpath=ancestor::*[@data-tag-input][1]')).toHaveAttribute('data-tags', 'example.org, example.com');
  await editor.getByRole('radiogroup', { name: 'Edit as' }).getByRole('radio', { name: 'Source' }).click();
  await expect(editor.getByRole('textbox', { name: /^Frontmatter/ })).toHaveValue(/allowlist:\n\s+- example\.org\n\s+- example\.com/);
});

// Review 08-2 finding 5: a failed vendors read showed as an empty vendor list in Preview.
test('review 08-2: a failed vendors read in the Preview section says why, never an empty list', async ({ page }) => {
  await page.route(TOOL, async (route) => {
    if (actionOf(route) === 'vendors') await route.fulfill({ json: { text: 'orchestration: e2e refusal of vendors', structuredContent: null, isError: true } });
    else await route.continue();
  });
  await connect(page);
  const editor = await openEditor(page, 'e2e-writer');
  await sectionOf(editor, 'Preview').click();
  const panel = editor.getByRole('region', { name: 'Preview' });
  await expect(panel.getByRole('alert').filter({ hasText: 'e2e refusal of vendors' })).toContainText('The vendors could not be read');
  // The agent's own vendor can still be previewed.
  await expect(panel.getByLabel('Vendor').locator('option')).toHaveText(["The agent's vendor"]);
});

// Review 08-2 finding 6: a failed validate or preview read blocked Run with no way to read it again.
test('review 08-2: the run dialog reads the check and the preview again from Try again', async ({ page }) => {
  const failing = new Set(['agentValidate', 'agentPreview']);
  await page.route(TOOL, async (route) => {
    const action = actionOf(route);
    if (failing.has(action)) await route.fulfill({ json: { text: `orchestration: e2e refusal of ${action}`, structuredContent: null, isError: true } });
    else await route.continue();
  });
  await connect(page);
  await page.goto('/#/shared/agents/e2e-writer');
  await page.getByRole('radiogroup', { name: 'Agent' }).getByRole('radio', { name: 'Run' }).click();
  await page.getByRole('button', { name: 'Run e2e-writer' }).click();
  const dialog = page.getByRole('dialog', { name: 'Run e2e-writer' });
  const checkFailed = dialog.getByRole('alert').filter({ hasText: 'e2e refusal of agentValidate' });
  const previewFailed = dialog.getByRole('alert').filter({ hasText: 'e2e refusal of agentPreview' });
  await expect(checkFailed).toBeVisible();
  await expect(previewFailed).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Run', exact: true })).toBeDisabled();
  failing.clear();
  await checkFailed.getByRole('button', { name: 'Try again' }).click();
  await expect(checkFailed).toHaveCount(0);
  await previewFailed.getByRole('button', { name: 'Try again' }).click();
  const preview = dialog.getByRole('region', { name: 'Preview for this prompt' });
  await expect(preview.getByRole('status').filter({ hasText: 'Ready to run with claude' })).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Run', exact: true })).toBeEnabled();
  await dialog.getByRole('button', { name: 'Cancel' }).click();
});

// Review 08-2 findings 1 and 7a: source mode could rename a stored agent, and the subtitle named a file.
test('review 08-2: a stored agent renamed in source mode cannot be saved, and the subtitle does not promise a file', async ({ page }) => {
  await connect(page);
  const editor = await openEditor(page, 'e2e-reviewer');
  await expect(editor.getByText("Saved in the project's policy", { exact: false })).toBeVisible();
  await expect(editor.getByText('.agents/agents/<name>.md')).toHaveCount(0);
  await editor.getByRole('radiogroup', { name: 'Edit as' }).getByRole('radio', { name: 'Source' }).click();
  const source = editor.getByRole('textbox', { name: /^Frontmatter/ });
  await source.fill((await source.inputValue()).replace(/^name: e2e-reviewer$/m, 'name: e2e-writer'));
  await expect(editor.getByRole('status').filter({ hasText: 'The name of a stored agent cannot change here' })).toContainText('Duplicate');
  await expect(editor.getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
  await source.fill((await source.inputValue()).replace(/^name: e2e-writer$/m, 'name: e2e-reviewer'));
  await expect(editor.getByRole('button', { name: 'Save', exact: true })).toBeEnabled();
});

// Review 08-2 finding 7b: the cap was copied once at mount; a module read that had not
// arrived, or failed, left a new agent without a cap and without a word.
test('review 08-2: a new agent gets the machine cost cap when it arrives late, and says when it could not be read', async ({ page }) => {
  let release: () => void = () => {};
  const arrived = new Promise<void>((resolve) => { release = resolve; });
  let mode: 'late' | 'fail' = 'late';
  await page.route(TOOL, async (route) => {
    if (actionOf(route) !== 'module') return route.continue();
    if (mode === 'fail') return route.fulfill({ json: { text: 'orchestration: e2e refusal of module', structuredContent: null, isError: true } });
    await arrived;
    const answer = await route.fetch();
    const json = await answer.json() as { structuredContent?: { module?: { machine?: Record<string, unknown> } } };
    const module = json.structuredContent?.module;
    if (module) module.machine = { ...(module.machine ?? {}), defaultMaxCostUsd: 4.25 };
    await route.fulfill({ response: answer, json });
  });
  await connect(page);
  await page.goto('/#/shared/agents');
  await page.getByRole('button', { name: 'New agent' }).click();
  let editor = page.getByRole('dialog', { name: 'New agent' });
  await sectionOf(editor, 'Budget').click();
  await expect(editor.getByLabel(/^Max cost per run/)).toHaveValue('');
  release();
  await expect(editor.getByLabel(/^Max cost per run/)).toHaveValue('4.25');
  await page.keyboard.press('Escape');
  await expect(editor).toHaveCount(0);
  mode = 'fail';
  await page.reload();
  await page.getByRole('button', { name: 'New agent' }).click();
  editor = page.getByRole('dialog', { name: 'New agent' });
  await expect(editor.getByRole('note').filter({ hasText: 'default cost cap could not be read' })).toContainText('e2e refusal of module');
});

// SPEC-08 U1: one write path; with the module off the orchestration sections are stored fields.
// Review 08-3 finding 1: a failed vendors read left the preview loading for ever and said "No vendor can run here".
test('review 08-3: a failed vendors read in the run dialog is said as one, the preview waits for a vendor, and Try again reads them', async ({ page }) => {
  let failing = true;
  await page.route(TOOL, async (route) => {
    if (failing && actionOf(route) === 'vendors') await route.fulfill({ json: { text: 'orchestration: e2e refusal of vendors', structuredContent: null, isError: true } });
    else await route.continue();
  });
  await connect(page);
  await page.goto('/#/shared/agents/e2e-writer');
  await page.getByRole('radiogroup', { name: 'Agent' }).getByRole('radio', { name: 'Run' }).click();
  await page.getByRole('button', { name: 'Run e2e-writer' }).click();
  const dialog = page.getByRole('dialog', { name: 'Run e2e-writer' });
  const failed = dialog.getByRole('alert').filter({ hasText: 'e2e refusal of vendors' });
  await expect(failed).toContainText('The vendors could not be read');
  await expect(dialog.getByRole('note').filter({ hasText: 'The vendors could not be read: orchestration: e2e refusal of vendors' })).toBeVisible();
  await expect(dialog.getByRole('note').filter({ hasText: 'No vendor can run here' })).toHaveCount(0);
  const preview = dialog.getByRole('region', { name: 'Preview for this prompt' });
  await expect(preview).toContainText('There is no preview without a vendor');
  await expect(preview).not.toContainText('Reading the preview');
  await expect(dialog.getByRole('button', { name: 'Run', exact: true })).toBeDisabled();
  failing = false;
  await failed.getByRole('button', { name: 'Try again' }).click();
  await expect(failed).toHaveCount(0);
  await expect(dialog.getByLabel('Vendor').locator('option')).toHaveText(['claude']);
  await expect(preview.getByRole('status').filter({ hasText: 'Ready to run with claude' })).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Run', exact: true })).toBeEnabled();
  await dialog.getByRole('button', { name: 'Cancel' }).click();
});

// Review 08-3 finding 2: Escape, the backdrop or the close button closed the dialog while Run was in flight.
test('review 08-3: the run dialog stays open while Run is in flight', async ({ page }) => {
  let release: () => void = () => {};
  const held = new Promise<void>((resolve) => { release = resolve; });
  await page.route(TOOL, async (route) => {
    if (actionOf(route) === 'runStart') await route.fulfill({ json: await held.then(() => ({ text: 'refused', structuredContent: null, isError: true })) });
    else await route.continue();
  });
  await connect(page);
  await page.goto('/#/shared/agents/e2e-writer');
  await page.getByRole('radiogroup', { name: 'Agent' }).getByRole('radio', { name: 'Run' }).click();
  await page.getByRole('button', { name: 'Run e2e-writer' }).click();
  const dialog = page.getByRole('dialog', { name: 'Run e2e-writer' });
  const run = dialog.getByRole('button', { name: 'Run', exact: true });
  await expect(run).toBeEnabled();
  await run.click();
  await expect(dialog.getByRole('button', { name: 'Run…' })).toBeDisabled();
  await page.keyboard.press('Escape');
  await expect(dialog).toBeVisible();
  await page.mouse.click(4, 400);
  await expect(dialog).toBeVisible();
  await dialog.getByRole('button', { name: 'Close', exact: true }).click();
  await expect(dialog).toBeVisible();
  release();
  await expect(dialog.getByRole('alert').filter({ hasText: 'The run was refused' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
});

// Review 08-3 finding 3: Cmd+K opened the palette over the editor; navigating from it lost the draft.
test('review 08-3: the command palette does not open over an open dialog', async ({ page }) => {
  await connect(page);
  const palette = page.getByRole('dialog', { name: 'Command palette' });
  const editor = await openEditor(page, 'e2e-reviewer');
  await editor.getByLabel(/^Description/).fill('Not saved words');
  await page.keyboard.press('ControlOrMeta+k');
  await expect(editor.getByLabel(/^Description/)).toHaveValue('Not saved words');
  await expect(palette).toHaveCount(0);
  // Escape still reaches the editor, which asks before it discards.
  await page.keyboard.press('Escape');
  const discard = page.getByRole('dialog', { name: 'Discard unsaved changes?' });
  await expect(discard).toBeVisible();
  await discard.getByRole('button', { name: 'Discard' }).click();
  await expect(editor).toHaveCount(0);
  // With no dialog open the palette opens and closes as before.
  await page.keyboard.press('ControlOrMeta+k');
  await expect(palette).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(palette).toHaveCount(0);
});

// Review 08-3 finding 4: an invalid number lost its text and its problem when its field was not shown.
test('review 08-3: an invalid number keeps its text and blocks Save across sections and source mode, until its value is replaced', async ({ page }) => {
  fs.writeFileSync(path.join(ALPHA_DIR, 'e2e-held.yaml'), 'id: e2e-held\nname: e2e-held\ndescription: First words\nbudget:\n  maxInputTokens: 20\n');
  ax('agent', 'create', 'e2e-held.yaml');
  await connect(page);
  const editor = await openEditor(page, 'e2e-held');
  const save = editor.getByRole('button', { name: 'Save', exact: true });
  const turns = editor.getByLabel(/^Max input tokens/);
  await sectionOf(editor, 'Budget').click();
  await turns.fill('0');
  await expect(editor.getByRole('alert').filter({ hasText: 'At least 1' })).toBeVisible();
  await expect(save).toBeDisabled();
  // A section switch keeps it.
  await sectionOf(editor, 'General').click();
  await expect(save).toBeDisabled();
  await expect(editor.getByRole('status').filter({ hasText: 'Fix budget.maxInputTokens' })).toBeVisible();
  await sectionOf(editor, 'Budget').click();
  await expect(turns).toHaveValue('0');
  await expect(editor.getByRole('alert').filter({ hasText: 'At least 1' })).toBeVisible();
  // So does source mode and back, while the stored value stays the same.
  const editAs = editor.getByRole('radiogroup', { name: 'Edit as' });
  await editAs.getByRole('radio', { name: 'Source' }).click();
  await expect(save).toBeDisabled();
  await editAs.getByRole('radio', { name: 'Form' }).click();
  await expect(turns).toHaveValue('0');
  await expect(save).toBeDisabled();
  // A value replaced under it in source mode ends the problem (review 08-1).
  await editAs.getByRole('radio', { name: 'Source' }).click();
  const source = editor.getByRole('textbox', { name: /^Frontmatter/ });
  await source.fill((await source.inputValue()).replace('maxInputTokens: 20', 'maxInputTokens: 9'));
  await editAs.getByRole('radio', { name: 'Form' }).click();
  await expect(turns).toHaveValue('9');
  await expect(save).toBeEnabled();

  // Taking the stored version replaces the value: a held problem goes with it, also when the number is the same.
  await turns.fill('0');
  await sectionOf(editor, 'General').click();
  await editor.getByLabel(/^Description/).fill('Changed in the editor');
  fs.writeFileSync(path.join(ALPHA_DIR, 'e2e-held.yaml'), 'id: e2e-held\nname: e2e-held\ndescription: Second words\nbudget:\n  maxInputTokens: 20\n');
  ax('agent', 'update', 'e2e-held', path.join(ALPHA_DIR, 'e2e-held.yaml'));
  // Fix the problem for the save, then hold it again after the conflict.
  await sectionOf(editor, 'Budget').click();
  await turns.fill('20');
  await save.click();
  const refused = editor.getByRole('alert').filter({ hasText: 'A newer version is stored' });
  await expect(refused).toBeVisible();
  await refused.getByRole('button', { name: 'Reload and compare' }).click();
  const stored = editor.getByRole('region', { name: 'Stored version' });
  await expect(stored).toContainText('description: Second words');
  await turns.fill('0');
  await sectionOf(editor, 'General').click();
  await expect(save).toBeDisabled();
  await stored.getByRole('button', { name: 'Take the stored version' }).click();
  await expect(editor.getByLabel(/^Description/)).toHaveValue('Second words');
  await expect(save).toBeEnabled();
  await sectionOf(editor, 'Budget').click();
  await expect(turns).toHaveValue('20');
  await expect(editor.getByRole('alert').filter({ hasText: 'At least 1' })).toHaveCount(0);
  await editor.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(editor).toHaveCount(0);
});

// Review 08-3 finding 5: fields stayed editable while Save was in flight, and the editor then closed over the new text.
test('review 08-3: the agent editor is read-only while Save is in flight', async ({ page }) => {
  let release: () => void = () => {};
  const held = new Promise<void>((resolve) => { release = resolve; });
  await page.route(/\/remote\/tools\/ax_policy_manage$/, async (route) => {
    if (actionOf(route) === 'save') await route.fulfill({ json: await held.then(() => ({ text: 'orchestration: e2e refusal of save', structuredContent: null, isError: true })) });
    else await route.continue();
  });
  await connect(page);
  const editor = await openEditor(page, 'e2e-reviewer');
  const description = editor.getByLabel(/^Description/);
  await description.fill('Saved words');
  await editor.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(editor.getByRole('button', { name: 'Saving…' })).toBeDisabled();
  await expect(description).toBeDisabled();
  await expect(sectionOf(editor, 'Budget')).toBeDisabled();
  await expect(editor.getByRole('radiogroup', { name: 'Edit as' }).getByRole('radio', { name: 'Source' })).toBeDisabled();
  release();
  await expect(editor.getByRole('alert').filter({ hasText: 'e2e refusal of save' })).toBeVisible();
  await expect(description).toBeEnabled();
  await expect(description).toHaveValue('Saved words');
  await editor.getByRole('button', { name: 'Cancel', exact: true }).click();
  await page.getByRole('dialog', { name: 'Discard unsaved changes?' }).getByRole('button', { name: 'Discard' }).click();
  await expect(editor).toHaveCount(0);
});

// Review 08-3 finding 6: closing the tab gave no warning while the editor held unsaved changes.
test('review 08-3: closing the tab warns while the agent editor has unsaved changes', async ({ page }) => {
  const unloadWarns = () => page.evaluate(() => {
    const event = new Event('beforeunload', { cancelable: true });
    window.dispatchEvent(event);
    return event.defaultPrevented;
  });
  await connect(page);
  const editor = await openEditor(page, 'e2e-reviewer');
  expect(await unloadWarns()).toBe(false);
  await editor.getByLabel(/^Description/).fill('Not saved words');
  expect(await unloadWarns()).toBe(true);
  await editor.getByRole('button', { name: 'Cancel', exact: true }).click();
  await page.getByRole('dialog', { name: 'Discard unsaved changes?' }).getByRole('button', { name: 'Discard' }).click();
  await expect(editor).toHaveCount(0);
  expect(await unloadWarns()).toBe(false);
});

/** Holds every call of `action` on `tool` until the returned release is called; then it is refused with `text`. */
async function holdAction(page: Page, tool: RegExp, action: string, text: string): Promise<() => void> {
  let release: () => void = () => {};
  const held = new Promise<void>((resolve) => { release = resolve; });
  await page.route(tool, async (route) => {
    if (actionOf(route) !== action) return route.continue();
    await held;
    await route.fulfill({ json: { text, structuredContent: null, isError: true } });
  });
  return release;
}

// Review 08-4 finding 1: the editor and the template and duplicate dialogs closed while their request was
// in flight, and its late answer then closed (or replaced) an editor opened after it, with its draft.
test('review 08-4: the agent editor stays open while Save is in flight, and Cancel is disabled', async ({ page }) => {
  const releaseSave = await holdAction(page, /\/remote\/tools\/ax_policy_manage$/, 'save', 'orchestration: e2e refusal of save');
  await connect(page);
  const discard = page.getByRole('dialog', { name: 'Discard unsaved changes?' });
  // The editor: Escape, the backdrop, the close button and Cancel do nothing while Save is in flight.
  const editor = await openEditor(page, 'e2e-reviewer');
  await editor.getByLabel(/^Description/).fill('Words in flight');
  await editor.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(editor.getByRole('button', { name: 'Saving…' })).toBeDisabled();
  await page.keyboard.press('Escape');
  await page.mouse.click(4, 400);
  await editor.getByRole('button', { name: 'Close', exact: true }).click();
  await expect(discard).toHaveCount(0);
  await expect(editor).toBeVisible();
  await expect(editor.getByRole('button', { name: 'Cancel', exact: true })).toBeDisabled();
  releaseSave();
  await expect(editor.getByRole('alert').filter({ hasText: 'e2e refusal of save' })).toBeVisible();
  await expect(editor.getByRole('button', { name: 'Cancel', exact: true })).toBeEnabled();
  await editor.getByRole('button', { name: 'Cancel', exact: true }).click();
  await discard.getByRole('button', { name: 'Discard' }).click();
  await expect(editor).toHaveCount(0);
});

test('review 08-4: the templates stay open while Install is in flight', async ({ page }) => {
  const releaseInstall = await holdAction(page, TOOL, 'templateInstall', 'orchestration: e2e refusal of install');
  await connect(page);
  await page.goto('/#/shared/agents');
  // The templates: no close while Install is in flight.
  await page.getByRole('button', { name: 'From a template' }).click();
  const drawer = page.getByRole('dialog', { name: 'New agent from a template' });
  await drawer.getByRole('list', { name: 'Templates' }).getByRole('button').first().click();
  await drawer.getByLabel(/^New agent's name/).fill('e2e-in-flight');
  await drawer.getByRole('button', { name: 'Install and customize' }).click();
  await expect(drawer.getByRole('button', { name: 'Installing…' })).toBeDisabled();
  await page.keyboard.press('Escape');
  await expect(drawer).toBeVisible();
  await page.mouse.click(4, 400);
  await drawer.getByRole('button', { name: 'Close', exact: true }).click();
  await expect(drawer).toBeVisible();
  releaseInstall();
  await expect(drawer.getByRole('alert').filter({ hasText: 'e2e refusal of install' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(drawer).toHaveCount(0);
});

test('review 08-4: Duplicate stays open while the copy is in flight, and Cancel is disabled', async ({ page }) => {
  const releaseClone = await holdAction(page, TOOL, 'agentClone', 'orchestration: e2e refusal of clone');
  await connect(page);
  // Duplicate: no close and no Cancel while the copy is in flight.
  await page.goto('/#/shared/agents/e2e-reviewer');
  await page.locator('.page-frame:not([hidden]) .detail-card').getByRole('button', { name: 'Duplicate' }).click();
  const copy = page.getByRole('dialog', { name: 'Duplicate e2e-reviewer' });
  await copy.getByRole('button', { name: 'Duplicate', exact: true }).click();
  await expect(copy.getByRole('button', { name: 'Duplicating…' })).toBeDisabled();
  await expect(copy.getByRole('button', { name: 'Cancel', exact: true })).toBeDisabled();
  await page.keyboard.press('Escape');
  await copy.getByRole('button', { name: 'Close', exact: true }).click();
  await expect(copy).toBeVisible();
  releaseClone();
  await expect(copy.getByRole('alert').filter({ hasText: 'e2e refusal of clone' })).toBeVisible();
  await copy.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(copy).toHaveCount(0);
});

// Review 08-4 finding 2: a machine cap that arrived in source mode went into the form only, so Save sent none,
// the editor counted it as a change, and the "could not be read" note looked at the form, not the source.
test('review 08-4: a machine cost cap that arrives in source mode is in the source, and the note follows the source', async ({ page }) => {
  let release: () => void = () => {};
  const arrived = new Promise<void>((resolve) => { release = resolve; });
  let mode: 'late' | 'fail' = 'late';
  await page.route(TOOL, async (route) => {
    if (actionOf(route) !== 'module') return route.continue();
    if (mode === 'fail') return route.fulfill({ json: { text: 'orchestration: e2e refusal of module', structuredContent: null, isError: true } });
    await arrived;
    const answer = await route.fetch();
    const json = await answer.json() as { structuredContent?: { module?: { machine?: Record<string, unknown> } } };
    const module = json.structuredContent?.module;
    if (module) module.machine = { ...(module.machine ?? {}), defaultMaxCostUsd: 4.25 };
    await route.fulfill({ response: answer, json });
  });
  await connect(page);
  await page.goto('/#/shared/agents');
  await page.getByRole('button', { name: 'New agent' }).click();
  let editor = page.getByRole('dialog', { name: 'New agent' });
  const editAs = editor.getByRole('radiogroup', { name: 'Edit as' });
  await editAs.getByRole('radio', { name: 'Source' }).click();
  const source = editor.getByRole('textbox', { name: /^Frontmatter/ });
  await expect(source).not.toContainText('maxCostUsd');
  release();
  await expect(source).toHaveValue(/maxCostUsd: 4\.25/);
  // Nothing was typed: the editor closes without asking.
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog', { name: 'Discard unsaved changes?' })).toHaveCount(0);
  await expect(editor).toHaveCount(0);
  // A cap set in the source ends the note that the machine's cap could not be read.
  mode = 'fail';
  await page.reload();
  await page.getByRole('button', { name: 'New agent' }).click();
  editor = page.getByRole('dialog', { name: 'New agent' });
  const note = editor.getByRole('note').filter({ hasText: 'default cost cap could not be read' });
  await expect(note).toBeVisible();
  await editAs.getByRole('radio', { name: 'Source' }).click();
  await source.fill(`${await source.inputValue()}budget:\n  maxCostUsd: 2\n`);
  await expect(note).toHaveCount(0);
});

// Review 08-4 finding 3: Take the stored version left a shown number field with its invalid text and alert, while Save was enabled.
test('review 08-4: Take the stored version replaces the text of a number field that is shown', async ({ page }) => {
  fs.writeFileSync(path.join(ALPHA_DIR, 'e2e-take.yaml'), 'id: e2e-take\nname: e2e-take\ndescription: First words\nbudget:\n  maxInputTokens: 20\n');
  ax('agent', 'create', 'e2e-take.yaml');
  await connect(page);
  const editor = await openEditor(page, 'e2e-take');
  const save = editor.getByRole('button', { name: 'Save', exact: true });
  await editor.getByLabel(/^Description/).fill('Changed in the editor');
  fs.writeFileSync(path.join(ALPHA_DIR, 'e2e-take.yaml'), 'id: e2e-take\nname: e2e-take\ndescription: Second words\nbudget:\n  maxInputTokens: 20\n');
  ax('agent', 'update', 'e2e-take', path.join(ALPHA_DIR, 'e2e-take.yaml'));
  await save.click();
  const refused = editor.getByRole('alert').filter({ hasText: 'A newer version is stored' });
  await refused.getByRole('button', { name: 'Reload and compare' }).click();
  const stored = editor.getByRole('region', { name: 'Stored version' });
  await expect(stored).toContainText('description: Second words');
  await sectionOf(editor, 'Budget').click();
  const tokens = editor.getByLabel(/^Max input tokens/);
  await tokens.fill('abc');
  await expect(editor.getByRole('alert').filter({ hasText: 'A number' })).toBeVisible();
  await expect(save).toBeDisabled();
  // Taken while the field is on screen: its text is the stored number, without the problem.
  await stored.getByRole('button', { name: 'Take the stored version' }).click();
  await expect(tokens).toHaveValue('20');
  await expect(editor.getByRole('alert').filter({ hasText: 'A number' })).toHaveCount(0);
  await expect(save).toBeEnabled();
  await page.keyboard.press('Escape');
  await expect(editor).toHaveCount(0);
});

// Review 08-4 finding 4: a schedules answer without a list was shown as "No schedule runs this agent".
test('review 08-4: the Scheduling section says an unreadable schedules answer, never no schedules', async ({ page }) => {
  await page.route(TOOL, async (route) => {
    if (actionOf(route) === 'schedules') await route.fulfill({ json: { text: '', structuredContent: { unexpected: true }, isError: false } });
    else await route.continue();
  });
  await connect(page);
  const editor = await openEditor(page, 'e2e-writer');
  await sectionOf(editor, 'Scheduling').click();
  await expect(editor.getByRole('alert').filter({ hasText: 'The answer holds no schedules.' })).toBeVisible();
  await expect(editor.getByText('No schedule runs this agent')).toHaveCount(0);
});

// Review 08-4 finding 5 (SPEC-08 C2): the Scheduling section lists the agent's schedules and opens the schedule editor.
test('review 08-4: the Scheduling section edits a schedule and adds one for this agent with the schedule editor', async ({ page }) => {
  await connect(page);
  const editor = await openEditor(page, 'e2e-writer');
  await sectionOf(editor, 'Scheduling').click();
  const list = editor.getByRole('list', { name: 'Schedules of e2e-writer' });
  await expect(list).toContainText('e2e-nightly');
  // Edit opens the existing schedule editor, in a dialog over the agent editor (review 08-5).
  await list.getByRole('button', { name: 'Edit e2e-nightly' }).click();
  const edit = page.getByRole('dialog', { name: 'Edit e2e-nightly' });
  await expect(edit.getByRole('textbox', { name: 'Id' })).toHaveValue('e2e-nightly');
  await edit.getByRole('textbox', { name: 'Prompt' }).fill('nightly notes from the agent editor');
  await edit.getByRole('button', { name: 'Check and preview' }).click();
  await edit.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText('The schedule was saved.')).toBeVisible();
  await expect(edit).toHaveCount(0);
  expect(ax('schedule', 'show', 'e2e-nightly', '--json')).toContain('nightly notes from the agent editor');
  // Add schedule: a new one with this agent chosen; the list shows it after the save.
  await editor.getByRole('button', { name: 'Add schedule' }).click();
  const added = page.getByRole('dialog', { name: 'New schedule' });
  await expect(added.getByRole('combobox', { name: 'Agent' })).toHaveValue('e2e-writer');
  // An open schedule form is a draft of its own: Escape asks before it closes, and only the question closes.
  await added.getByRole('textbox', { name: 'Id' }).fill('e2e-from-editor');
  await page.keyboard.press('Escape');
  const discard = page.getByRole('dialog', { name: 'Discard the schedule changes?' });
  await expect(discard).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(discard).toHaveCount(0);
  await expect(added.getByRole('textbox', { name: 'Id' })).toHaveValue('e2e-from-editor');
  await added.getByRole('button', { name: 'Check and preview' }).click();
  await added.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText('The schedule was stored, paused.')).toBeVisible();
  await expect(added).toHaveCount(0);
  await expect(list).toContainText('e2e-from-editor');
  await expect(list.getByRole('button', { name: 'Edit e2e-from-editor' })).toBeVisible();
  // The focus is back on Add schedule, in the agent editor.
  await expect(editor.getByRole('button', { name: 'Add schedule' })).toBeFocused();
  // With no form open and nothing changed, Escape closes the editor without asking.
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog', { name: /^Discard/ })).toHaveCount(0);
  await expect(editor).toHaveCount(0);
  ax('schedule', 'delete', 'e2e-from-editor');
});

/** The schedule form opened from the agent editor, whatever holds it. */
const scheduleForm = (page: Page, name: string) => page.locator(`:is([role="dialog"], section)[aria-label="${name}"]`);
/** Whether a control takes a pointer click now: something laid over it does not. */
const takesClick = (target: ReturnType<Page['locator']>) => target.click({ trial: true, timeout: 1_500 }).then(() => true, () => false);
/** The dialog that holds the keyboard focus, and the focused control's name. */
const focusNow = (page: Page) => page.evaluate(() => {
  const el = document.activeElement as HTMLElement | null;
  return { dialog: el?.closest('[role="dialog"]')?.getAttribute('aria-label') ?? null, name: el?.getAttribute('aria-label') || el?.textContent?.trim() || el?.tagName || null };
});

// Review 08-5 finding 1: a schedule form open in the Scheduling section was dropped without asking by a section
// switch, Edit as Source, Take the stored version, or another Edit or Add schedule replacing it.
test('review 08-5: an open schedule form is not dropped by a section switch, source mode or another Edit, and closing it asks first', async ({ page }) => {
  await connect(page);
  const editor = await openEditor(page, 'e2e-writer');
  await sectionOf(editor, 'Scheduling').click();
  await editor.getByRole('button', { name: 'Add schedule' }).click();
  const form = scheduleForm(page, 'New schedule');
  const id = form.getByRole('textbox', { name: 'Id', exact: true });
  await id.fill('e2e-held-form');
  // Nothing of the agent editor under the form takes a click: each would drop the typed form without asking.
  const under: [string, ReturnType<Page['locator']>][] = [
    ['the section General', sectionOf(editor, 'General')],
    ['Edit as Source', editor.getByRole('radiogroup', { name: 'Edit as' }).getByRole('radio', { name: 'Source' })],
    ['Edit e2e-nightly', editor.getByRole('list', { name: 'Schedules of e2e-writer' }).getByRole('button', { name: 'Edit e2e-nightly' })],
  ];
  for (const [what, target] of under) {
    await expect(target).toBeVisible();
    expect(await takesClick(target), `${what} takes a click while the schedule form is open`).toBe(false);
  }
  // Nor does the keyboard reach them: Tab stays in the form.
  for (let i = 0; i < 40; i += 1) {
    await page.keyboard.press('Tab');
    expect((await focusNow(page)).dialog, `Tab ${i + 1} leaves the schedule form`).toBe('New schedule');
  }
  // Closing the form with typed text asks first; Escape on the question closes the question only.
  const question = page.getByRole('dialog', { name: 'Discard the schedule changes?' });
  await id.focus();
  await page.keyboard.press('Escape');
  await expect(question).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(question).toHaveCount(0);
  await expect(id).toHaveValue('e2e-held-form');
  await form.getByRole('button', { name: 'Cancel', exact: true }).click();
  await question.getByRole('button', { name: 'Discard' }).click();
  await expect(form).toHaveCount(0);
  // The agent editor stays on Scheduling, unchanged: Escape closes it without a question.
  await expect(sectionOf(editor, 'Scheduling')).toHaveAttribute('aria-current', 'true');
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog', { name: 'Discard unsaved changes?' })).toHaveCount(0);
  await expect(editor).toHaveCount(0);
  expect(ax('schedule', 'list', '--json')).not.toContain('e2e-held-form');
});

// Review 08-5 finding 2: the agent's Save with a schedule form open saved, closed the editor and lost the form.
test('review 08-5: the agent Save cannot close the editor over an open schedule form, whose text stays', async ({ page }) => {
  await connect(page);
  const editor = await openEditor(page, 'e2e-writer');
  await editor.getByLabel(/^Description/).fill('Changed beside a schedule form');
  await sectionOf(editor, 'Scheduling').click();
  await editor.getByRole('button', { name: 'Add schedule' }).click();
  const form = scheduleForm(page, 'New schedule');
  await form.getByRole('textbox', { name: 'Id', exact: true }).fill('e2e-held-save');
  const agentSave = editor.locator('.dialog-foot').getByRole('button', { name: 'Save', exact: true });
  await expect(agentSave).toBeEnabled();
  expect(await takesClick(agentSave), 'the agent Save takes a click while the schedule form is open').toBe(false);
  await expect(form.getByRole('textbox', { name: 'Id', exact: true })).toHaveValue('e2e-held-save');
  await expect(editor).toBeVisible();
  // Once the form is closed, the agent saves as before.
  await page.keyboard.press('Escape');
  await page.getByRole('dialog', { name: 'Discard the schedule changes?' }).getByRole('button', { name: 'Discard' }).click();
  await agentSave.click();
  await expect(page.getByText('e2e-writer is saved.')).toBeVisible();
  expect(agentFile('e2e-writer')).toContain('Changed beside a schedule form');
});

// Review 08-5 finding 3 (WCAG 2.4.3): the focus fell to <body>, outside the modal drawer, when the focused control
// went away: Add schedule replaced by the form, the form's Save or Close, Take the stored version, Keep my changes.
test('review 08-5: keyboard focus stays in the dialog when a schedule form opens and closes', async ({ page }) => {
  await connect(page);
  const editor = await openEditor(page, 'e2e-writer');
  await sectionOf(editor, 'Scheduling').click();
  // Add schedule by keyboard: the focus goes into the form, and back to Add schedule when it closes.
  await editor.getByRole('button', { name: 'Add schedule' }).focus();
  await page.keyboard.press('Enter');
  await expect(scheduleForm(page, 'New schedule').getByRole('textbox', { name: 'Id', exact: true })).toBeVisible();
  expect((await focusNow(page)).dialog, 'the focus after Add schedule').toBe('New schedule');
  await scheduleForm(page, 'New schedule').getByRole('button', { name: 'Cancel', exact: true }).focus();
  await page.keyboard.press('Enter');
  await expect(scheduleForm(page, 'New schedule')).toHaveCount(0);
  expect(await focusNow(page), 'the focus after the form closed').toEqual({ dialog: 'Edit e2e-writer', name: 'Add schedule' });
  // Edit: the same, back to the Edit button of that schedule.
  await editor.getByRole('button', { name: 'Edit e2e-nightly' }).focus();
  await page.keyboard.press('Enter');
  await expect(scheduleForm(page, 'Edit e2e-nightly').getByRole('textbox', { name: 'Id', exact: true })).toHaveValue('e2e-nightly');
  expect((await focusNow(page)).dialog, 'the focus after Edit').toBe('Edit e2e-nightly');
  await page.keyboard.press('Escape');
  await expect(scheduleForm(page, 'Edit e2e-nightly')).toHaveCount(0);
  expect(await focusNow(page), 'the focus after the edit closed').toEqual({ dialog: 'Edit e2e-writer', name: 'Edit e2e-nightly' });
  await page.keyboard.press('Escape');
  await expect(editor).toHaveCount(0);
});

test('review 08-5: keyboard focus stays in the editor after Take the stored version, Keep my changes, and a Tab from outside', async ({ page }) => {
  fs.writeFileSync(path.join(ALPHA_DIR, 'e2e-focus.yaml'), 'id: e2e-focus\nname: e2e-focus\ndescription: First words\n');
  ax('agent', 'create', 'e2e-focus.yaml');
  await connect(page);
  // Take the stored version and Keep my changes go away when chosen: the focus stays in the editor.
  const editor = await openEditor(page, 'e2e-focus');
  const conflict = async (draft: string, stored: string) => {
    await editor.getByLabel(/^Description/).fill(draft);
    fs.writeFileSync(path.join(ALPHA_DIR, 'e2e-focus.yaml'), `id: e2e-focus\nname: e2e-focus\ndescription: ${stored}\n`);
    ax('agent', 'update', 'e2e-focus', path.join(ALPHA_DIR, 'e2e-focus.yaml'));
    await editor.locator('.dialog-foot').getByRole('button', { name: 'Save', exact: true }).click();
    await editor.getByRole('alert').filter({ hasText: 'A newer version is stored' }).getByRole('button', { name: 'Reload and compare' }).click();
    const region = editor.getByRole('region', { name: 'Stored version' });
    await expect(region).toContainText(stored);
    return region;
  };
  let stored = await conflict('Draft words', 'Second words');
  await stored.getByRole('button', { name: 'Take the stored version' }).focus();
  await page.keyboard.press('Enter');
  await expect(stored).toHaveCount(0);
  expect.soft((await focusNow(page)).dialog, 'the focus after Take the stored version').toBe('Edit e2e-focus');
  stored = await conflict('Kept words', 'Third words');
  await stored.getByRole('button', { name: 'Keep my changes' }).focus();
  await page.keyboard.press('Enter');
  await expect(stored).toHaveCount(0);
  expect.soft((await focusNow(page)).dialog, 'the focus after Keep my changes').toBe('Edit e2e-focus');
  // A Tab or Shift+Tab from a control outside the dialog, in the middle of the page under it, comes back into it.
  const outside = () => page.evaluate(() => {
    const controls = Array.from(document.querySelectorAll<HTMLElement>('main button, main a[href]')).filter((el) => !el.closest('[role="dialog"]'));
    controls[Math.floor(controls.length / 2)]?.focus();
    return document.activeElement?.closest('[role="dialog"]') === null && document.activeElement !== document.body;
  });
  expect(await outside(), 'a control outside the dialog has the focus').toBe(true);
  await page.keyboard.press('Tab');
  expect.soft((await focusNow(page)).dialog, 'the focus after a Tab from outside').toBe('Edit e2e-focus');
  expect(await outside(), 'a control outside the dialog has the focus').toBe(true);
  await page.keyboard.press('Shift+Tab');
  expect.soft((await focusNow(page)).dialog, 'the focus after a Shift+Tab from outside').toBe('Edit e2e-focus');
  await page.keyboard.press('Escape');
  await page.getByRole('dialog', { name: 'Discard unsaved changes?' }).getByRole('button', { name: 'Discard' }).click();
  await expect(editor).toHaveCount(0);
});

// Review 08-5 finding 5: a schedule save in flight was not covered by the editor's busy guard: Escape and Discard
// closed the editor while the save still landed, and the question said that what is stored stays as it is.
test('review 08-5: while a schedule save is in flight, Escape neither closes the form nor offers to discard', async ({ page }) => {
  const release = await holdAction(page, TOOL, 'scheduleSave', 'orchestration: e2e refusal of the schedule save');
  await connect(page);
  const editor = await openEditor(page, 'e2e-writer');
  await sectionOf(editor, 'Scheduling').click();
  await editor.getByRole('button', { name: 'Add schedule' }).click();
  const form = scheduleForm(page, 'New schedule');
  await form.getByRole('textbox', { name: 'Id', exact: true }).fill('e2e-in-flight');
  await form.getByRole('button', { name: 'Check and preview' }).click();
  await form.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(form.getByRole('button', { name: 'Saving…' })).toBeDisabled();
  await page.keyboard.press('Escape');
  // Give a question the time to appear: none may.
  await page.waitForTimeout(500);
  await expect(page.getByRole('dialog', { name: /^Discard/ })).toHaveCount(0);
  await expect(form).toBeVisible();
  await expect(editor).toBeVisible();
  release();
  await expect(page.getByText('e2e refusal of the schedule save')).toBeVisible();
  await expect(form.getByRole('textbox', { name: 'Id', exact: true })).toHaveValue('e2e-in-flight');
  await page.keyboard.press('Escape');
  await page.getByRole('dialog', { name: 'Discard the schedule changes?' }).getByRole('button', { name: 'Discard' }).click();
  await expect(form).toHaveCount(0);
  await expect(editor).toBeVisible();
});

// Review 08-5 finding 6: Escape in the template search closed the whole dialog.
test('review 08-5: Escape in the template search clears it and keeps the templates open', async ({ page }) => {
  await connect(page);
  await page.goto('/#/shared/agents');
  await page.getByRole('button', { name: 'From a template' }).click();
  const drawer = page.getByRole('dialog', { name: 'New agent from a template' });
  const search = drawer.getByRole('searchbox', { name: 'Search templates' });
  await search.fill('review');
  await page.keyboard.press('Escape');
  await expect(search).toHaveValue('');
  await expect(drawer).toBeVisible();
  // An empty search: Escape closes the dialog, as in any other field.
  await page.keyboard.press('Escape');
  await expect(drawer).toHaveCount(0);
});

// Review 08-5 finding 7: the schedule form's card put an <h2> under the section's <h3> inside the drawer.
test('review 08-5: the schedule form opened from the agent editor keeps the heading order', async ({ page }) => {
  await connect(page);
  const editor = await openEditor(page, 'e2e-writer');
  await sectionOf(editor, 'Scheduling').click();
  await editor.getByRole('button', { name: 'Add schedule' }).click();
  const form = scheduleForm(page, 'New schedule');
  await form.getByRole('textbox', { name: 'Id', exact: true }).fill('e2e-headings');
  await form.getByRole('button', { name: 'Check and preview' }).click();
  await expect(form.getByRole('heading', { name: 'Next ten' })).toBeVisible();
  const dialogs = await page.evaluate(() => Array.from(document.querySelectorAll('[role="dialog"]')).map((dialog) => ({
    name: dialog.getAttribute('aria-label'),
    levels: Array.from(dialog.querySelectorAll('h1, h2, h3, h4, h5, h6')).filter((h) => (h as HTMLElement).offsetParent !== null).map((h) => Number(h.tagName[1])),
  })));
  for (const { name, levels } of dialogs) {
    // The title is the one top heading; below it a level goes one deeper at most.
    levels.slice(1).forEach((level, i) => {
      expect(level, `${name}: heading ${i + 2} of ${levels.join(', ')}`).toBeGreaterThan(levels[0]!);
      expect(level, `${name}: heading ${i + 2} of ${levels.join(', ')}`).toBeLessThanOrEqual(levels[i]! + 1);
    });
  }
  await axeClean(page, 'schedule form over the agent editor');
});

// Review 08-6 finding 1: the module switched off elsewhere while a schedule form was open in the agent editor
// unmounted the form without the discard question, and it came back empty once the module was on again.
test('review 08-6: a schedule form open when the module goes off elsewhere keeps its text, disables Save, and keeps the focus in the drawer', async ({ page }) => {
  await connect(page);
  const editor = await openEditor(page, 'e2e-writer');
  await sectionOf(editor, 'Scheduling').click();
  await editor.getByRole('button', { name: 'Add schedule' }).click();
  const form = scheduleForm(page, 'New schedule');
  const id = form.getByRole('textbox', { name: 'Id', exact: true });
  await id.fill('e2e-held-off');
  await form.getByRole('button', { name: 'Check and preview' }).click();
  const save = form.getByRole('button', { name: 'Save', exact: true });
  await expect(save).toBeEnabled();
  ax('settings', 'set', 'orchestration.enabled=false');
  try {
    // Both reads see the module off: the agent editor's own and the schedule form's.
    await expect(editor.getByText('Agent orchestration is off: Vendor and model')).toBeVisible({ timeout: 25_000 });
    await expect(save).toBeDisabled({ timeout: 25_000 });
    await expect(form).toBeVisible();
    await expect(id).toHaveValue('e2e-held-off');
    await expect(form.getByText('The draft is kept here; it can be saved once the module is on again.')).toBeVisible();
    expect((await focusNow(page)).dialog, 'the focus while the module is off').toMatch(/^(New schedule|Edit e2e-writer)$/);
    // Closing the form still asks; after it the focus is in the agent editor, though Add schedule is gone.
    await form.getByRole('button', { name: 'Cancel', exact: true }).click();
    await page.getByRole('dialog', { name: 'Discard the schedule changes?' }).getByRole('button', { name: 'Discard' }).click();
    await expect(form).toHaveCount(0);
    expect((await focusNow(page)).dialog, 'the focus after the form closed').toBe('Edit e2e-writer');
  } finally {
    ax('settings', 'set', 'orchestration.enabled=true');
  }
  // With the module on again the list is back, and no empty form reappears.
  await expect(editor.getByRole('button', { name: 'Add schedule' })).toBeVisible({ timeout: 25_000 });
  await expect(form).toHaveCount(0);
  expect(ax('schedule', 'list', '--json')).not.toContain('e2e-held-off');
  await page.keyboard.press('Escape');
  await expect(editor).toHaveCount(0);
});

// Review 08-6 finding 2: closing the tab gave no warning while a schedule form opened from the agent editor held text.
test('review 08-6: closing the tab warns while a schedule form from the agent editor has unsaved changes', async ({ page }) => {
  const unloadWarns = () => page.evaluate(() => {
    const event = new Event('beforeunload', { cancelable: true });
    window.dispatchEvent(event);
    return event.defaultPrevented;
  });
  await connect(page);
  const editor = await openEditor(page, 'e2e-writer');
  await sectionOf(editor, 'Scheduling').click();
  await editor.getByRole('button', { name: 'Add schedule' }).click();
  const form = scheduleForm(page, 'New schedule');
  await expect(form.getByRole('textbox', { name: 'Id', exact: true })).toBeVisible();
  expect(await unloadWarns(), 'an untouched schedule form').toBe(false);
  await form.getByRole('textbox', { name: 'Id', exact: true }).fill('e2e-unload');
  expect(await unloadWarns(), 'a schedule form with typed text').toBe(true);
  await form.getByRole('button', { name: 'Cancel', exact: true }).click();
  await page.getByRole('dialog', { name: 'Discard the schedule changes?' }).getByRole('button', { name: 'Discard' }).click();
  await expect(form).toHaveCount(0);
  expect(await unloadWarns(), 'after the form was discarded').toBe(false);
  await page.keyboard.press('Escape');
  await expect(editor).toHaveCount(0);
});

test('08 U1: an open editor keeps its draft when the module goes off elsewhere, says nothing runs, and still saves', async ({ page }) => {
  await connect(page);
  const editor = await openEditor(page, 'e2e-reviewer');
  await sectionOf(editor, 'Budget').click();
  await editor.getByLabel(/^Max turns/).fill('7');
  ax('settings', 'set', 'orchestration.enabled=false');
  try {
    const note = editor.getByRole('note').filter({ hasText: 'Agent orchestration is off' });
    await expect(note).toContainText('stored; nothing runs', { timeout: 25_000 });
    await expect(editor.getByLabel(/^Max turns/)).toHaveValue('7');
    await editor.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(page.getByText('e2e-reviewer is saved.')).toBeVisible();
    expect(agentFile('e2e-reviewer')).toContain('maxTurns: 7');
  } finally {
    ax('settings', 'set', 'orchestration.enabled=true');
  }
});

// SPEC-08 scenario 8: a save over a newer version is refused; the editor offers reload and compare.
test('08 scenario 8: a save over a newer version offers reload and compare, and keeping the draft saves it', async ({ page, context }) => {
  await connect(page);
  const editor = await openEditor(page, 'e2e-writer');
  await editor.getByLabel(/^Description/).fill('Changed in the first window');
  // Another window saves first.
  const other = await context.newPage();
  const second = await openEditor(other, 'e2e-writer');
  await second.getByLabel(/^Owner/).fill('second-window');
  await second.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(other.getByText('e2e-writer is saved.')).toBeVisible();
  await other.close();
  await editor.getByRole('button', { name: 'Save', exact: true }).click();
  const refused = editor.getByRole('alert').filter({ hasText: 'A newer version is stored' });
  await expect(refused).toBeVisible();
  await expect(editor.getByLabel(/^Description/)).toHaveValue('Changed in the first window');
  await refused.getByRole('button', { name: 'Reload and compare' }).click();
  const stored = editor.getByRole('region', { name: 'Stored version' });
  await expect(stored).toContainText('owner: second-window');
  await stored.getByRole('button', { name: 'Keep my changes' }).click();
  await editor.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText('e2e-writer is saved.')).toBeVisible();
  expect(agentFile('e2e-writer')).toContain('Changed in the first window');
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
    const note = page.getByRole('dialog').getByText('The draft is kept here; it can be saved once the module is on again.');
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
    const note = page.getByRole('dialog').getByText('The draft is kept here; it can be saved once the module is on again.');
    await expect(note).toBeVisible();
    expect((await note.boundingBox())!.y).toBeLessThan((await save.boundingBox())!.y);
  } finally {
    ax('settings', 'set', 'orchestration.enabled=true');
  }
});

test('review 11: a new agent from a template sees the module go off elsewhere and disables Install', async ({ page }) => {
  await connect(page);
  await page.goto('/#/shared/agents');
  await page.getByRole('button', { name: 'From a template' }).click();
  const drawer = page.getByRole('dialog', { name: 'New agent from a template' });
  await drawer.getByRole('list', { name: 'Templates' }).getByRole('button').first().click();
  const install = drawer.getByRole('button', { name: 'Install', exact: true });
  await expect(install).toBeEnabled();
  ax('settings', 'set', 'orchestration.enabled=false');
  try {
    await expect(install).toBeDisabled({ timeout: 25_000 });
    await expect(drawer.getByRole('button', { name: 'Install and customize' })).toBeDisabled();
    await expect(drawer.getByText('Agent orchestration is off: a template can be installed once it is on again.')).toBeVisible();
  } finally {
    ax('settings', 'set', 'orchestration.enabled=true');
  }
});

test('review 11: a new schedule whose refresh fails after the module went off says the state is the last one read', async ({ page }) => {
  await connect(page);
  await page.goto('/#/agents/schedules');
  await page.getByRole('button', { name: 'New schedule' }).click();
  const note = page.getByRole('dialog').getByText(/The draft is kept here; it can be saved once the module is on again/);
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

// SPEC-08 U3 and scenario 2: pickers with search and scope; exactly the chosen items are saved,
// and the preview of the draft holds the chosen rule, with where each item comes from.
test('08 scenario 2: the pickers search and filter, save exactly the chosen items, and the preview shows them', async ({ page }) => {
  fs.writeFileSync(path.join(ALPHA_DIR, 'e2e-picks.yaml'), 'id: e2e-picks\nname: e2e-picks\ndescription: Picks its context\nvendor: claude\n');
  ax('agent', 'create', 'e2e-picks.yaml');
  const options = JSON.parse(ax('agent', 'context-options', '--json')) as { skills: { name: string; scope: string }[]; rules: { id: string; alwaysApply: boolean }[] };
  const skill = options.skills[0]!.name;
  const rule = (options.rules.find((r) => !r.alwaysApply) ?? options.rules[0]!).id;
  await connect(page);
  const editor = await openEditor(page, 'e2e-picks');
  await sectionOf(editor, 'Skills and rules').click();
  const skills = editor.getByRole('group', { name: 'Skills', exact: true });
  // Search narrows the list; a search that matches nothing says so.
  await editor.getByRole('searchbox', { name: 'Search skills' }).fill('zz-no-such-skill');
  await expect(skills).toContainText('Nothing matches.');
  await editor.getByRole('searchbox', { name: 'Search skills' }).fill(skill);
  await expect(pick(editor, 'Skills', skill)).toBeVisible();
  // The scope filter keeps only that scope's items.
  const scope = options.skills[0]!.scope === 'global' ? 'project' : 'global';
  await editor.getByLabel('Scope of skills').selectOption(scope);
  await expect(pick(editor, 'Skills', skill)).toHaveCount(0);
  await editor.getByLabel('Scope of skills').selectOption('all');
  await pick(editor, 'Skills', skill).check();
  await pick(editor, 'Rules', rule).check();
  const chosen = editor.getByRole('list', { name: 'Skills the agent gets' });
  await expect(chosen).toContainText(`${skill} set here`);
  // The preview of the draft, before it is saved.
  await sectionOf(editor, 'Preview').click();
  await editor.getByLabel(/^Task text/).fill('check the notes');
  await editor.getByRole('button', { name: 'Preview the draft' }).click();
  await expect(editor.getByRole('status').filter({ hasText: 'Not ready to run' })).toContainText('the draft has changes that are not saved');
  await expect(editor.locator('.agent-preview')).toContainText(rule);
  await expect(editor.getByRole('table', { name: 'Controls on claude' })).toBeVisible();
  // A change after the preview says the preview is old.
  await editor.getByLabel(/^Task text/).fill('check the notes again');
  await expect(editor.getByRole('status').filter({ hasText: 'The draft changed since this preview' })).toBeVisible();
  await editor.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText('e2e-picks is saved.')).toBeVisible();
  const file = agentFile('e2e-picks');
  expect(file).toMatch(new RegExp(`skills:\\s*\\n\\s*- ${skill}\\s*\\n`));
  expect(file).toMatch(new RegExp(`rules:\\s*\\n\\s*- ${rule}\\s*\\n`));
});

// SPEC-08 U5 and scenario 4: readiness per vendor; a vendor that cannot run here can be stored.
test('08 scenario 4: the vendor choice shows readiness, and a vendor not runnable here is said so', async ({ page }) => {
  await connect(page);
  const editor = await openEditor(page, 'e2e-reviewer');
  await sectionOf(editor, 'Vendor and model').click();
  const vendor = editor.getByLabel('Vendor', { exact: true });
  await expect(vendor).toHaveValue('claude');
  // The stand-in claude runs here; authentication is never checked.
  await expect(editor.getByTestId('vendor-readiness')).toHaveText(/^Runnable here; runtime (not )?verified; authentication not checked$/);
  const notRunnable = vendor.locator('option', { hasText: '(not runnable here)' });
  expect(await notRunnable.count()).toBeGreaterThan(0);
  await vendor.selectOption(await notRunnable.first().getAttribute('value') ?? '');
  await expect(editor.getByTestId('vendor-readiness')).toHaveText(/^Not runnable: /);
  await expect(editor.getByLabel(/^Model/)).toBeVisible();
  await expect(editor.getByText("ax has no model catalog")).toBeVisible();
});

// SPEC-08 scenario 5: on claude a network allowlist is an instruction only; the tool lists are a claim.
test('08 scenario 5: on claude a network allowlist cannot be enforced and the tool lists are claimed, not verified', async ({ page }) => {
  fs.writeFileSync(path.join(ALPHA_DIR, 'e2e-enforced.yaml'), 'id: e2e-enforced\nname: e2e-enforced\ndescription: Restricted\nvendor: claude\n');
  ax('agent', 'create', 'e2e-enforced.yaml');
  await connect(page);
  const editor = await openEditor(page, 'e2e-enforced');
  await sectionOf(editor, 'Permissions').click();
  await editor.getByLabel('Network').selectOption('allowlist');
  await editor.getByLabel(/^Hosts/).fill('example.org');
  await editor.getByLabel(/^Allowed tools/).fill('Read, Grep');
  await editor.getByRole('button', { name: 'Check enforcement' }).click();
  const table = editor.getByRole('table', { name: 'Controls on claude' });
  await expect(table.getByRole('row', { name: /^Network/ })).toContainText('Cannot be enforced on this runtime: an instruction only');
  await expect(table.getByRole('row', { name: /^Tool lists/ })).toContainText('Claimed, not verified');
});

// SPEC-08 U7 and scenario 6: search, preview, install under a new id, customize, duplicate.
test('08 scenario 6: templates are searched and previewed, installed under a new id or customized, and an agent is duplicated', async ({ page }) => {
  await connect(page);
  await page.goto('/#/shared/agents');
  await page.getByRole('button', { name: 'From a template' }).click();
  const drawer = page.getByRole('dialog', { name: 'New agent from a template' });
  // The seeded machine sets claude as its default runtime: an install gets it (the "no vendor" hint is gone).
  await expect(drawer).toContainText('Its vendor is claude, the machine default.');
  const templates = drawer.getByRole('list', { name: 'Templates' });
  await expect(templates.getByRole('button').first()).toBeVisible();
  const all = await templates.getByRole('button').count();
  expect(all).toBeGreaterThan(1);
  await drawer.getByRole('searchbox', { name: 'Search templates' }).fill('review');
  await expect.poll(() => templates.getByRole('button').count()).toBeLessThan(all);
  expect(await templates.getByRole('button').count()).toBeGreaterThan(0);
  await drawer.getByRole('searchbox', { name: 'Search templates' }).fill('zz-no-such-template');
  await expect(templates).toContainText('Nothing matches.');
  await drawer.getByRole('searchbox', { name: 'Search templates' }).fill('');
  // The preview is the definition, read-only.
  const first = templates.getByRole('button').first();
  const name = (await first.locator('strong').textContent())!;
  await first.click();
  await expect(first).toHaveAttribute('aria-pressed', 'true');
  await expect(drawer.getByLabel(`Definition of ${name}`)).toContainText('instructions:');
  // A taken name is said before anything is sent.
  const newId = drawer.getByLabel(/^New agent's name/);
  await newId.fill('e2e-writer');
  await expect(drawer.getByRole('alert').filter({ hasText: 'e2e-writer is taken' })).toBeVisible();
  await expect(drawer.getByRole('button', { name: 'Install', exact: true })).toBeDisabled();
  await newId.fill('e2e-from-template');
  await drawer.getByRole('button', { name: 'Install', exact: true }).click();
  await expect(page.getByText('e2e-from-template is installed, off.')).toBeVisible();
  await expect(page).toHaveURL(/#\/shared\/agents\/e2e-from-template$/);
  const installed = agentFile('e2e-from-template');
  expect(installed).toContain('vendor: claude');
  expect(installed).toContain('enabled: false');
  // Customize: install, then the editor opens on the new agent.
  await page.getByRole('button', { name: 'From a template' }).click();
  await drawer.getByRole('list', { name: 'Templates' }).getByRole('button').first().click();
  await newId.fill('e2e-customized');
  await drawer.getByRole('button', { name: 'Install and customize' }).click();
  const editor = page.getByRole('dialog', { name: 'Edit e2e-customized' });
  await expect(editor.getByRole('navigation', { name: 'Sections' })).toBeVisible();
  await expect(editor.getByLabel(/^Description/)).not.toHaveValue('');
  await editor.getByRole('button', { name: 'Cancel' }).click();
  // Duplicate: a new agent, off, with the same definition.
  await page.goto('/#/shared/agents/e2e-reviewer');
  await page.locator('.page-frame:not([hidden]) .detail-card').getByRole('button', { name: 'Duplicate' }).click();
  const copy = page.getByRole('dialog', { name: 'Duplicate e2e-reviewer' });
  await expect(copy.getByLabel(/^Name of the copy/)).toHaveValue('e2e-reviewer-copy');
  await copy.getByRole('button', { name: 'Duplicate', exact: true }).click();
  await expect(page.getByText('e2e-reviewer-copy is a copy of e2e-reviewer, off.')).toBeVisible();
  await expect(page).toHaveURL(/#\/shared\/agents\/e2e-reviewer-copy$/);
  const copied = agentFile('e2e-reviewer-copy');
  expect(copied).toContain('Reviews the seeded project');
  expect(copied).toContain('enabled: false');
});

// SPEC-08 U2 and scenario 11: compare a version, restore it as a new one; a stale restore is refused.
test('08 scenario 11: an earlier version is compared and restored as a new version; a stale restore is a conflict', async ({ page }) => {
  fs.writeFileSync(path.join(ALPHA_DIR, 'e2e-history.yaml'), 'id: e2e-history\nname: e2e-history\ndescription: First words\n');
  ax('agent', 'create', 'e2e-history.yaml');
  fs.writeFileSync(path.join(ALPHA_DIR, 'e2e-history.yaml'), 'id: e2e-history\nname: e2e-history\ndescription: Second words\nmodel: e2e-model\n');
  ax('agent', 'update', 'e2e-history', path.join(ALPHA_DIR, 'e2e-history.yaml'));
  await connect(page);
  let editor = await openEditor(page, 'e2e-history');
  await sectionOf(editor, 'Version history').click();
  const versions = editor.getByRole('table', { name: 'Versions of e2e-history' });
  await expect(versions.getByRole('row')).toHaveCount(3);
  await editor.getByRole('button', { name: 'Compare v1' }).click();
  const compare = editor.getByRole('region', { name: 'Compare versions' });
  await expect(compare).toContainText('First words');
  await expect(compare).toContainText('Second words');
  await editor.getByRole('button', { name: 'Restore v1' }).click();
  const confirm = page.getByRole('dialog', { name: 'Restore v1 of e2e-history?' });
  await expect(confirm).toContainText('no version is removed');
  await confirm.getByRole('button', { name: 'Restore' }).click();
  await expect(page.getByText('e2e-history: v1 is restored as v3.')).toBeVisible();
  const restored = ax('agent', 'export', 'e2e-history');
  expect(restored).toContain('First words');
  expect(restored).not.toContain('e2e-model');
  // A version stored after the editor opened: the restore is refused, nothing is written.
  editor = await openEditor(page, 'e2e-history');
  fs.writeFileSync(path.join(ALPHA_DIR, 'e2e-history.yaml'), 'id: e2e-history\nname: e2e-history\ndescription: Third words\n');
  ax('agent', 'update', 'e2e-history', path.join(ALPHA_DIR, 'e2e-history.yaml'));
  await sectionOf(editor, 'Version history').click();
  await editor.getByRole('button', { name: 'Restore v2' }).click();
  await page.getByRole('dialog', { name: 'Restore v2 of e2e-history?' }).getByRole('button', { name: 'Restore' }).click();
  await expect(editor.getByRole('alert').filter({ hasText: 'A newer version is stored' })).toBeVisible();
  expect(ax('agent', 'export', 'e2e-history')).toContain('Third words');
});

test('08 scenario 9: the run dialog previews the prompt, refuses Start on a validation error, and the started run is queued and completes', async ({ page }) => {
  await connect(page);
  // A refused check: the verdict the server would give for a definition that no longer saves.
  let invalid = true;
  await page.route(TOOL, async (route) => {
    if (invalid && actionOf(route) === 'agentValidate') {
      await route.fulfill({ json: { text: 'not valid', structuredContent: { valid: false, problem: 'e2e: skill ghost does not exist' }, isError: false } });
    } else {
      await route.continue();
    }
  });
  await page.goto('/#/shared/agents/e2e-writer');
  await page.getByRole('radiogroup', { name: 'Agent' }).getByRole('radio', { name: 'Run' }).click();
  await page.getByRole('button', { name: 'Run e2e-writer' }).click();
  let dialog = page.getByRole('dialog', { name: 'Run e2e-writer' });
  await expect(dialog.getByRole('alert').filter({ hasText: 'e2e: skill ghost does not exist' })).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Run', exact: true })).toBeDisabled();
  await expect(dialog.getByRole('note').filter({ hasText: 'The agent is not valid: e2e: skill ghost does not exist' })).toBeVisible();
  await dialog.getByRole('button', { name: 'Cancel' }).click();
  invalid = false;

  await page.getByRole('button', { name: 'Run e2e-writer' }).click();
  dialog = page.getByRole('dialog', { name: 'Run e2e-writer' });
  // Only vendors that can run here are offered; the stand-in claude is one.
  await expect(dialog.getByLabel('Vendor').locator('option')).toHaveText(['claude']);
  await dialog.getByRole('textbox', { name: 'Prompt' }).fill('scenario nine notes');
  const preview = dialog.getByRole('region', { name: 'Preview for this prompt' });
  await expect(preview.getByRole('status').filter({ hasText: 'Ready to run with claude' })).toBeVisible();
  await expect(preview.getByRole('table', { name: 'Controls on claude' })).toBeVisible();
  await expect(preview.getByText('Context a run gets')).toBeVisible();
  // e2e-writer holds the grants for what claude does not enforce: nothing to accept.
  await expect(dialog.getByRole('checkbox', { name: /^Run although/ })).toHaveCount(0);
  await dialog.getByRole('button', { name: 'Run', exact: true }).click();
  const started = dialog.getByRole('region', { name: 'The started run' });
  await expect(started.getByRole('status')).toContainText(/is (pending|queued|preparing|running|completed)/);
  // The stand-in runtime finishes it; the dialog follows it until it is over.
  await expect(started.getByTestId('run-state')).toHaveText('completed', { timeout: 60_000 });
  await dialog.getByRole('button', { name: 'Done' }).click();
  await expect(dialog).toHaveCount(0);

  // An agent without grants: Start waits for an operator to accept what claude does not enforce.
  await page.goto('/#/shared/agents/e2e-reviewer');
  await page.getByRole('radiogroup', { name: 'Agent' }).getByRole('radio', { name: 'Run' }).click();
  await page.getByRole('button', { name: 'Run e2e-reviewer' }).click();
  dialog = page.getByRole('dialog', { name: 'Run e2e-reviewer' });
  const accept = dialog.getByRole('checkbox', { name: /^Run although .* not enforced on claude/ });
  await expect(accept).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Run', exact: true })).toBeDisabled();
  await expect(dialog.getByRole('note').filter({ hasText: /^Accept that / })).toBeVisible();
  await accept.check();
  await expect(dialog.getByRole('button', { name: 'Run', exact: true })).toBeEnabled();
  await axeClean(page, 'run dialog');
  await page.setViewportSize({ width: 390, height: 844 });
  await noSidewaysScroll(page, 'run dialog at 390');
  await expect(dialog.getByRole('button', { name: 'Run', exact: true })).toBeInViewport();
  await dialog.getByRole('button', { name: 'Cancel' }).click();
});

// SPEC-08 scenario 10: grants and widening are decided by the server (SPEC-05 X13, X15).
test('08 scenario 10: a save that widens the parent is refused with the server text, and a key without the admin grant reads agents only', async ({ page, browser }) => {
  const parent = path.join(ALPHA_DIR, '..', 'e2e-narrow-parent.yaml');
  fs.writeFileSync(parent, 'id: e2e-narrow-parent\nname: e2e-narrow-parent\ndescription: A parent that reads files only\nvendor: claude\npermissions: { filesystem: read }\n');
  fs.writeFileSync(path.join(ALPHA_DIR, '..', 'e2e-narrow-child.yaml'), 'id: e2e-narrow-child\nname: e2e-narrow-child\ndescription: A child of the narrow parent\nparent: e2e-narrow-parent\n');
  ax('agent', 'create', parent);
  ax('agent', 'create', path.join(ALPHA_DIR, '..', 'e2e-narrow-child.yaml'));
  await connect(page);
  const editor = await openEditor(page, 'e2e-narrow-child');
  await sectionOf(editor, 'Permissions').click();
  // Grants are not a form field: they are an operator's decision, checked by the server.
  await expect(editor.getByText(/Grants are an operator's decision/)).toBeVisible();
  await editor.getByLabel('Files').selectOption('write');
  await editor.getByRole('button', { name: 'Save', exact: true }).click();
  const refused = editor.getByRole('alert').filter({ hasText: 'The change was refused' });
  await expect(refused).toContainText('would grant more');
  // The draft is kept, and nothing was written.
  await expect(editor.getByLabel('Files')).toHaveValue('write');
  expect(agentFile('e2e-narrow-child')).not.toContain('write');

  // A key without the admin grant: the agent can be read, not changed or run.
  const reader = await browser.newPage();
  try {
    await connect(reader, env('AX_E2E_CONTEXT_KEY'), 'Alpha reader');
    await reader.goto('/#/shared/agents/e2e-writer');
    const detail = reader.locator('.page-frame:not([hidden]) .detail-card');
    await expect(detail.locator('.detail-title')).toHaveText('e2e-writer');
    await expect(detail.getByRole('button', { name: 'Edit', exact: true })).toHaveCount(0);
    await expect(detail.getByRole('button', { name: 'Duplicate' })).toHaveCount(0);
    await expect(detail.getByRole('switch')).toHaveCount(0);
    await expect(reader.getByRole('button', { name: 'Run e2e-writer' })).toHaveCount(0);
  } finally {
    await reader.close();
  }
});

// SPEC-08 scenario 12 (SPEC-05 X18): a global agent is read and run from here, never changed.
test('08 scenario 12: a global agent opens read-only', async ({ page }) => {
  const file = path.join(ALPHA_DIR, '..', 'e2e-global.yaml');
  fs.writeFileSync(file, 'id: e2e-global\nname: e2e-global\ndescription: A machine agent\nvendor: claude\n');
  ax('agent', 'create', file, '--global');
  await connect(page);
  await page.goto('/#/shared/agents');
  await page.getByRole('list', { name: 'Global agents' }).getByRole('button', { name: /^e2e-global\b/ }).click();
  const detail = page.locator('.page-frame:not([hidden]) .detail-card');
  await expect(detail.getByRole('note').filter({ hasText: 'Global agents are changed on the machine' })).toBeVisible();
  await expect(detail.getByLabel('Source')).toContainText('"id": "e2e-global"');
  await expect(detail.getByRole('button', { name: 'Edit', exact: true })).toHaveCount(0);
  await expect(detail.getByRole('button', { name: 'Duplicate' })).toHaveCount(0);
  await expect(detail.getByRole('switch')).toHaveCount(0);
  await axeClean(page, 'global agent');
});

// SPEC-08 08-F: the editor, its preview and the templates fit each width and pass axe.
for (const size of WIDTHS) {
  test(`08 at ${size.width} px the agent editor, its preview and the templates fit and pass axe`, async ({ page }) => {
    await page.setViewportSize({ width: size.width, height: size.height });
    await connect(page);
    const editor = await openEditor(page, 'e2e-writer');
    await noSidewaysScroll(page, `editor at ${size.width}`);
    await axeClean(page, `editor at ${size.width}`);
    await expect(editor.getByRole('button', { name: 'Save', exact: true })).toBeInViewport();
    await sectionOf(editor, 'Preview').click();
    await editor.getByRole('button', { name: 'Preview the draft' }).click();
    await expect(editor.getByRole('table', { name: 'Controls on claude' })).toBeVisible();
    await noSidewaysScroll(page, `preview at ${size.width}`);
    await axeClean(page, `preview at ${size.width}`);
    await page.screenshot({ path: path.join(SHOTS, '..', '08', `editor-preview-${size.width}.jpg`), type: 'jpeg', quality: 70 });
    await page.keyboard.press('Escape');
    await expect(editor).toHaveCount(0);

    await page.goto('/#/shared/agents');
    await page.getByRole('button', { name: 'From a template' }).click();
    const templates = page.getByRole('dialog', { name: 'New agent from a template' });
    await templates.getByRole('list', { name: 'Templates' }).getByRole('button').first().click();
    await expect(templates.getByRole('region', { name: 'Template preview' }).locator('pre')).toBeVisible();
    await noSidewaysScroll(page, `templates at ${size.width}`);
    await axeClean(page, `templates at ${size.width}`);
    await page.screenshot({ path: path.join(SHOTS, '..', '08', `templates-${size.width}.jpg`), type: 'jpeg', quality: 70 });
  });
}

// ---- SPEC-09 09-D: the schedule editor per kind, duplicate, upcoming times, blocking reasons, events ----

const SHOTS_09 = path.resolve(process.cwd(), '../../../docs/specs/agent-orchestration-overhaul/evidence/09');
/** A schedule stored through the headless ax, as a JSON file in alpha. */
const storeSchedule = (body: Record<string, unknown>, enabled = false) => {
  const file = path.join(ALPHA_DIR, `${String(body.id)}.json`);
  fs.writeFileSync(file, JSON.stringify(body));
  ax('schedule', 'create', file, '--create');
  if (enabled) ax('schedule', 'resume', String(body.id));
};
const dropSchedule = (id: string) => { if (ax('schedule', 'list').includes(id)) ax('schedule', 'delete', id); };
const shownSchedule = (id: string) => JSON.parse(ax('schedule', 'show', id, '--json')) as { schedule: Record<string, unknown> & { trigger: Record<string, unknown> }; enabled: boolean };
const scheduleRow = (page: Page, id: string) => page.getByRole('table', { name: 'Schedules' }).getByRole('row').filter({ has: page.getByRole('cell', { name: id, exact: true }) });

test('09-1: an event schedule with a filter and a debounce is checked, stored paused, resumed, paused, duplicated paused and deleted', async ({ page }) => {
  test.setTimeout(120_000);
  for (const id of ['e2e-on-deploy', 'e2e-on-deploy-2']) dropSchedule(id);
  fs.mkdirSync(SHOTS_09, { recursive: true });
  await connect(page);
  await page.goto('/#/agents/schedules');
  await page.getByRole('button', { name: 'New schedule' }).click();
  const editor = page.getByRole('dialog', { name: 'New schedule' });
  await editor.getByRole('textbox', { name: 'Id' }).fill('e2e-on-deploy');
  await editor.getByRole('combobox', { name: 'Agent' }).selectOption('e2e-writer');
  // C2: a new schedule runs once after missed times.
  await expect(editor.getByRole('combobox', { name: 'After the scheduler was down' })).toHaveValue('runOnce');
  await editor.getByRole('radiogroup', { name: 'Trigger' }).getByRole('radio', { name: 'event' }).click();
  // G13: the types ax records, each with its source, and a labelled custom type.
  const type = editor.getByRole('combobox', { name: 'Event type' });
  await expect(type.getByRole('option')).toHaveText(['run.completed', 'run.failed', 'spec.updated', 'spec.approved', 'plan.updated', 'plan.approved', 'memory.changed', 'git.commit', 'Custom (ax event emit custom.…)']);
  await expect(editor.getByText(/ax records it for each new commit/)).toBeVisible();
  await type.selectOption('custom');
  await editor.getByRole('textbox', { name: 'Custom event name' }).fill('e2e-deploy');
  await editor.getByRole('button', { name: 'Add filter row' }).click();
  await editor.getByRole('textbox', { name: 'Filter key 1' }).fill('env');
  await editor.getByRole('textbox', { name: 'Filter value 1' }).fill('prod');
  await editor.getByRole('textbox', { name: /^Debounce/ }).fill('30');
  // Client checks mirror the server's bounds and name the field; Check waits for them.
  await editor.getByRole('textbox', { name: /^Max depth/ }).fill('0');
  await expect(editor.getByText('Max depth (maxDepth) is a whole number from 1 to 10.')).toBeVisible();
  await expect(editor.getByRole('button', { name: 'Check and preview' })).toBeDisabled();
  await editor.getByRole('textbox', { name: /^Max depth/ }).fill('2');
  await expect(editor.getByRole('textbox', { name: /^Runs per hour/ })).toHaveAttribute('placeholder', '12 (the default for events)');
  await page.screenshot({ path: path.join(SHOTS_09, 'editor-event-1280.jpg'), fullPage: true, type: 'jpeg', quality: 70 });
  await editor.getByRole('button', { name: 'Check and preview' }).click();
  await expect(editor.getByRole('region', { name: 'Preview' })).toContainText('No fire time of its own');
  // A refusal by the server names the field, and the draft stays: the save goes out once with maxDepth 11.
  let tamper = true;
  await page.route(TOOL, async (route) => {
    const body = route.request().postDataJSON() as { arguments: { action?: string; body?: { trigger?: Record<string, unknown> } } };
    if (tamper && body.arguments.action === 'scheduleSave' && body.arguments.body?.trigger) {
      tamper = false;
      body.arguments.body.trigger.maxDepth = 11;
      await route.continue({ postData: JSON.stringify(body) });
    } else await route.continue();
  });
  await editor.getByRole('button', { name: 'Save', exact: true }).click();
  const refused = editor.getByRole('alert').filter({ hasText: 'The schedule was not saved' });
  await expect(refused).toContainText('maxDepth is 1 to 10, not 11');
  await expect(editor.getByRole('textbox', { name: 'Filter value 1' })).toHaveValue('prod');
  await page.unrouteAll({ behavior: 'wait' });
  await editor.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText('The schedule was stored, paused.')).toBeVisible();
  const stored = shownSchedule('e2e-on-deploy');
  expect(stored.enabled).toBe(false);
  expect(stored.schedule.missed).toBe('runOnce');
  expect(stored.schedule.trigger).toEqual({ kind: 'event', eventType: 'custom.e2e-deploy', filter: { env: 'prod' }, debounceSecs: 30, cooldownSecs: 0, maxDepth: 2, allowSelf: false, maxAgeSecs: 3600 });
  // Resume, then pause.
  const row = scheduleRow(page, 'e2e-on-deploy');
  await expect(row).toContainText('paused');
  await row.getByRole('button', { name: 'Resume e2e-on-deploy' }).click();
  await expect(row.getByRole('button', { name: 'Pause e2e-on-deploy' })).toBeVisible();
  await expect(row).toContainText('active');
  // U4: the table says what it does in words, not tokens.
  await expect(row).toContainText('When a custom.e2e-deploy event is recorded whose payload has env = prod');
  await row.getByRole('button', { name: 'Pause e2e-on-deploy' }).click();
  await expect(row.getByRole('button', { name: 'Resume e2e-on-deploy' })).toBeVisible();
  // Duplicate: a taken id is refused and said; a new id gives a paused copy with every field.
  await row.getByRole('button', { name: 'Duplicate e2e-on-deploy' }).click();
  const dup = page.getByRole('dialog', { name: 'Duplicate e2e-on-deploy' });
  await dup.getByRole('textbox', { name: 'New id' }).fill('e2e-nightly');
  await dup.getByRole('button', { name: 'Duplicate', exact: true }).click();
  await expect(dup.getByRole('alert')).toContainText('That id is taken');
  await dup.getByRole('textbox', { name: 'New id' }).fill('e2e-on-deploy-2');
  await page.screenshot({ path: path.join(SHOTS_09, 'duplicate-1280.jpg'), type: 'jpeg', quality: 70 });
  await dup.getByRole('button', { name: 'Duplicate', exact: true }).click();
  await expect(dup).toHaveCount(0);
  await expect(page.getByText('e2e-on-deploy-2 is a paused copy of e2e-on-deploy')).toBeVisible();
  const copy = shownSchedule('e2e-on-deploy-2');
  expect(copy.enabled).toBe(false);
  expect(copy.schedule.trigger).toEqual(stored.schedule.trigger);
  await expect(scheduleRow(page, 'e2e-on-deploy-2')).toContainText('paused');
  // Delete asks first, for each.
  for (const id of ['e2e-on-deploy-2', 'e2e-on-deploy']) {
    await scheduleRow(page, id).getByRole('button', { name: `Delete ${id}` }).click();
    await page.getByRole('dialog', { name: `Delete ${id}?` }).getByRole('button', { name: 'Delete' }).click();
    await expect(scheduleRow(page, id)).toHaveCount(0);
  }
  expect(ax('schedule', 'list')).not.toContain('e2e-on-deploy');
});

test.describe('09-2 in Tokyo', () => {
  test.use({ timezoneId: 'Asia/Tokyo' });

  test('09-2: the Upcoming list and the week calendar show three schedules with your time and the schedule\'s own clock', async ({ page }) => {
    test.setTimeout(120_000);
    const ids = ['e2e-up-a', 'e2e-up-b', 'e2e-up-c'];
    for (const id of ids) dropSchedule(id);
    // Three zones; the viewer is in Tokyo (+09:00, no clock changes).
    storeSchedule({ id: 'e2e-up-a', agent: 'e2e-writer', trigger: { kind: 'cron', expression: '0 9 * * *' }, timezone: 'Asia/Kolkata', overlap: 'skip', missed: 'skip', prompt: 'a' }, true);
    storeSchedule({ id: 'e2e-up-b', agent: 'e2e-writer', trigger: { kind: 'cron', expression: '15 6 * * *' }, timezone: 'UTC', overlap: 'queue', missed: 'skip', prompt: 'b' }, true);
    storeSchedule({ id: 'e2e-up-c', agent: 'e2e-writer', trigger: { kind: 'cron', expression: '0 9 * * 1-5' }, timezone: 'Europe/Amsterdam', overlap: 'skip', missed: 'runOnce', prompt: 'c' }, true);
    try {
      fs.mkdirSync(SHOTS_09, { recursive: true });
      await connect(page);
      await page.goto('/#/agents/schedules');
      const card = page.getByRole('region', { name: 'Upcoming', exact: true });
      const list = card.getByRole('region', { name: 'Upcoming times' });
      const item = (id: string) => list.locator(`[data-schedule="${id}"]`).first();
      // Each time: the viewer's time and the schedule's own clock with offset and zone.
      await expect(item('e2e-up-a')).toContainText('12:30 your time');
      await expect(item('e2e-up-a')).toContainText(/\d{4}-\d\d-\d\d 09:00 \+05:30 Asia\/Kolkata/);
      await expect(item('e2e-up-b')).toContainText('15:15 your time');
      await expect(item('e2e-up-b')).toContainText(/06:15 \+00:00 UTC/);
      await expect(item('e2e-up-c')).toContainText(/1[67]:00 your time/);
      await expect(item('e2e-up-c')).toContainText(/09:00 \+0[12]:00 Europe\/Amsterdam/);
      // Policies in words.
      await expect(item('e2e-up-b')).toContainText('If a run is still going: queue this one');
      // In order within a day that has all three.
      const orders = await list.locator('section').evaluateAll((days) => days.map((day) => [...day.querySelectorAll('[data-schedule]')].map((li) => li.getAttribute('data-schedule'))));
      expect(orders.some((order) => JSON.stringify(order.filter((id) => id?.startsWith('e2e-up-'))) === JSON.stringify(['e2e-up-a', 'e2e-up-b', 'e2e-up-c']))).toBe(true);
      await card.screenshot({ path: path.join(SHOTS_09, 'upcoming-list-1280.jpg'), type: 'jpeg', quality: 70 });
      // The week calendar: seven days, the same times.
      await card.getByRole('radiogroup', { name: 'Upcoming view' }).getByRole('radio', { name: 'Week' }).click();
      const week = card.getByRole('region', { name: 'Week calendar' });
      await expect(week.locator('section')).toHaveCount(7);
      await expect(week.locator('[data-schedule="e2e-up-a"]').first()).toContainText('12:30 your time');
      await expect(week.locator('[data-schedule="e2e-up-a"]').first()).toContainText('+05:30 Asia/Kolkata');
      await axeClean(page, 'upcoming week at 1280');
      await card.screenshot({ path: path.join(SHOTS_09, 'upcoming-week-1280.jpg'), type: 'jpeg', quality: 70 });
      // A failed read is said with Try again, never as an empty list; an empty window says so.
      let answer: 'refuse' | 'empty' = 'refuse';
      await page.route(TOOL, async (route) => {
        if (actionOf(route) !== 'scheduleUpcoming') return route.continue();
        if (answer === 'refuse') return route.fulfill({ json: { text: 'orchestration: e2e refusal of scheduleUpcoming', structuredContent: null, isError: true } });
        return route.fulfill({ json: { text: '0 fire times', structuredContent: { from: 0, to: 1, entries: [], capped: false, cap: 500 }, isError: false } });
      });
      await page.reload();
      const failed = page.getByRole('region', { name: 'Upcoming', exact: true }).getByRole('alert');
      await expect(failed).toContainText('The upcoming times could not be read');
      await expect(failed).toContainText('e2e refusal of scheduleUpcoming');
      await expect(page.getByRole('region', { name: 'Upcoming', exact: true }).getByText('Nothing fires this week')).toHaveCount(0);
      answer = 'empty';
      await failed.getByRole('button', { name: 'Try again' }).click();
      await expect(page.getByRole('region', { name: 'Upcoming', exact: true }).getByText('Nothing fires this week')).toBeVisible();
      await page.unrouteAll({ behavior: 'wait' });
    } finally {
      for (const id of ids) dropSchedule(id);
    }
  });
});

test('09-3: the Events page lists an event with its correlation, source and outcome per schedule; the detail links to the run; the filters narrow the list', async ({ page }) => {
  test.setTimeout(180_000);
  for (const id of ['e2e-on-x', 'e2e-on-x-paused']) dropSchedule(id);
  storeSchedule({ id: 'e2e-on-x', agent: 'e2e-writer', trigger: { kind: 'event', eventType: 'custom.e2e-x' }, timezone: 'UTC', overlap: 'skip', missed: 'skip', prompt: 'on x' }, true);
  storeSchedule({ id: 'e2e-on-x-paused', agent: 'e2e-writer', trigger: { kind: 'event', eventType: 'custom.e2e-x' }, timezone: 'UTC', overlap: 'skip', missed: 'skip', prompt: 'on x' });
  try {
    const event = JSON.parse(ax('event', 'emit', 'custom.e2e-x', '--source', 'e2e-ci', '--payload', '{"env":"prod"}', '--json')) as { id: string; correlationId: string };
    // The harness's service handles it: one schedule started a run.
    let runId = '';
    await expect.poll(() => {
      const found = (JSON.parse(ax('event', 'list', '--type', 'custom.e2e-x', '--json')) as { id: string; outcomeSummary: string }[]).find((e) => e.id === event.id);
      return found?.outcomeSummary ?? '';
    }, { timeout: 60_000 }).toBe('1 schedule: 1 started');
    await connect(page);
    await page.goto('/#/agents/events');
    // G13: no webhook is promised; the sources that exist are listed.
    await expect(page.getByText(/by a webhook/)).toHaveCount(0);
    await expect(page.getByText(/Which events exist: 8 types ax records/)).toBeVisible();
    const filters = page.getByRole('form', { name: 'Filter events' });
    await filters.getByRole('textbox', { name: 'Type' }).fill('custom.e2e-x');
    await filters.getByRole('button', { name: 'Apply filters' }).click();
    const table = page.getByRole('table', { name: 'Events' });
    const row = table.getByRole('row').filter({ hasText: 'custom.e2e-x' }).first();
    await expect(row).toContainText('external: e2e-ci');
    await expect(row).toContainText('1 schedule: 1 started');
    await expect(row).toContainText(event.correlationId.slice(0, 8));
    await expect(table.getByRole('row').filter({ hasText: 'custom.e2e-seeded' })).toHaveCount(0);
    await row.getByRole('button', { name: /^Open event custom\.e2e-x/ }).click();
    const drawer = page.getByRole('dialog');
    const listening = drawer.getByRole('region', { name: 'Listening schedules' });
    await expect(listening.locator('[data-schedule="e2e-on-x"]')).toContainText('started');
    await expect(listening.locator('[data-schedule="e2e-on-x-paused"]')).toContainText('the schedule is paused');
    await expect(drawer.getByLabel('Payload')).toContainText('"env": "prod"');
    await axeClean(page, 'event drawer at 1280');
    await page.screenshot({ path: path.join(SHOTS_09, 'event-drawer-1280.jpg'), type: 'jpeg', quality: 70 });
    const link = listening.locator('[data-schedule="e2e-on-x"]').getByRole('link', { name: /^run / });
    runId = String(await link.getAttribute('href')).split('run%3A')[1] ?? '';
    expect(runId).not.toBe('');
    await link.click();
    await expect(page).toHaveURL(/#\/agents\/runs\/run%3A/);
    const runDialog = page.getByRole('dialog', { name: `Run ${runId.slice(0, 8)}` });
    await expect(runDialog).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(runDialog).toHaveCount(0);
    await expect(page).toHaveURL(/#\/agents\/runs$/);
    // Runs this event started: the Runs page filtered on the server.
    await page.goto('/#/agents/events');
    await filters.getByRole('textbox', { name: 'Type' }).fill('custom.e2e-x');
    await filters.getByRole('button', { name: 'Apply filters' }).click();
    await table.getByRole('row').filter({ hasText: 'custom.e2e-x' }).first().getByRole('button', { name: /^Open event/ }).click();
    await page.getByRole('dialog').getByRole('link', { name: 'Runs this event started' }).click();
    await expect(page.getByRole('heading', { name: `Runs started by event ${event.id}` })).toBeVisible();
    await expect(page.getByRole('table', { name: 'Runs' }).getByRole('row')).toHaveCount(2);
    // The filters narrow the list: an outcome no schedule had, then the correlation.
    await page.goto('/#/agents/events');
    await filters.getByRole('combobox', { name: 'Outcome' }).selectOption('refused');
    await filters.getByRole('textbox', { name: 'Type' }).fill('custom.e2e-x');
    await filters.getByRole('button', { name: 'Apply filters' }).click();
    await expect(page.getByText('No events match these filters.')).toBeVisible();
    await filters.getByRole('combobox', { name: 'Outcome' }).selectOption('');
    await filters.getByRole('textbox', { name: 'Type' }).fill('');
    await filters.getByRole('textbox', { name: 'Correlation' }).fill(event.correlationId);
    await filters.getByRole('button', { name: 'Apply filters' }).click();
    await expect(table.getByRole('row').filter({ hasText: 'custom.e2e-x' })).toHaveCount(1);
    await expect(table.getByRole('row').filter({ hasText: 'custom.e2e-seeded' })).toHaveCount(0);
    // From run: the run.completed event that the started run caused, once it has ended.
    await expect.poll(() => (JSON.parse(ax('event', 'list', '--from-run', runId, '--json')) as unknown[]).length, { timeout: 90_000 }).toBeGreaterThan(0);
    await filters.getByRole('textbox', { name: 'Correlation' }).fill('');
    await filters.getByRole('textbox', { name: 'From run' }).fill(runId);
    await filters.getByRole('button', { name: 'Apply filters' }).click();
    await expect(table.getByRole('row').filter({ hasText: /run\.(completed|failed)/ }).first()).toContainText(`run ${runId.slice(0, 8)}`);
    await expect(table.getByRole('row').filter({ hasText: 'custom.e2e-x' })).toHaveCount(0);
  } finally {
    for (const id of ['e2e-on-x', 'e2e-on-x-paused']) dropSchedule(id);
  }
});

test('09-4: a refused fire reads "Not firing" with the reason and what to do, its time in the drawer, not "active"', async ({ page }) => {
  test.setTimeout(90_000);
  dropSchedule('e2e-idle-manual');
  if (!ax('agent', 'list').includes('e2e-idle')) {
    fs.writeFileSync(path.join(ALPHA_DIR, 'e2e-idle.yaml'), 'id: e2e-idle\nname: e2e-idle\ndescription: Disabled to refuse its fires\nvendor: claude\n');
    ax('agent', 'create', 'e2e-idle.yaml');
  }
  storeSchedule({ id: 'e2e-idle-manual', agent: 'e2e-idle', trigger: { kind: 'manual' }, timezone: 'UTC', overlap: 'skip', missed: 'skip', prompt: 'idle' }, true);
  ax('agent', 'disable', 'e2e-idle');
  try {
    await connect(page);
    await page.goto('/#/agents/schedules');
    const row = scheduleRow(page, 'e2e-idle-manual');
    await expect(row).toContainText('active');
    await row.getByRole('button', { name: 'Run now e2e-idle-manual' }).click();
    // SPEC-09 U7, review 09-3: the status is "Not firing", what the Status filter groups on; the server's
    // sentence "Not firing: <reason> — <advice>" is a second line.
    await expect(row.getByText('Not firing', { exact: true })).toBeVisible();
    await expect(row.locator('[data-field="refused-detail"]')).toHaveText(/^Not firing: .*e2e-idle.*disabled.* — \S/);
    await expect(row).not.toContainText('Last fire refused');
    await expect(row).not.toContainText('active');
    const statusFilter = page.getByRole('combobox', { name: 'Filter schedules by status' });
    await expect(statusFilter.locator('option', { hasText: /^Not firing$/ })).toHaveCount(1);
    await expect(statusFilter.locator('option', { hasText: 'disabled' })).toHaveCount(0);
    await statusFilter.selectOption('Not firing');
    await expect(row).toBeVisible();
    await statusFilter.selectOption('');
    await row.getByRole('button', { name: 'Open e2e-idle-manual' }).click();
    const drawer = page.getByRole('dialog', { name: 'e2e-idle-manual' });
    const last = drawer.getByRole('region', { name: 'Last fire of e2e-idle-manual' });
    await expect(last.locator('strong')).toHaveText(/^Not firing: .*e2e-idle.*disabled.* — \S/);
    await expect(last.locator('[data-field="refused-at"]')).toHaveText(/^Refused at .+\.$/);
    await expect(last).toContainText('refused');
    await expect(last).toContainText('none was started');
    await axeClean(page, 'refused fire drawer at 1280');
    await page.screenshot({ path: path.join(SHOTS_09, 'not-firing-1280.jpg'), type: 'jpeg', quality: 70 });
    // The CLI says the same reason.
    expect(ax('schedule', 'show', 'e2e-idle-manual')).toMatch(/e2e-idle.*disabled/);
  } finally {
    dropSchedule('e2e-idle-manual');
  }
});

for (const size of WIDTHS) {
  test(`09-5 at ${size.width} px: the event fields, the Upcoming calendar, Duplicate and the event drawer fit, scroll nowhere sideways and pass axe`, async ({ page }) => {
    test.setTimeout(150_000);
    dropSchedule('e2e-fit');
    storeSchedule({ id: 'e2e-fit', agent: 'e2e-writer', trigger: { kind: 'cron', expression: '0 9 * * *' }, timezone: 'Europe/Amsterdam', overlap: 'skip', missed: 'runOnce', prompt: 'fit' }, true);
    ax('event', 'emit', 'custom.e2e-fit', '--source', 'e2e-ci', '--payload', '{"env":"prod"}');
    try {
      fs.mkdirSync(SHOTS_09, { recursive: true });
      await page.setViewportSize({ width: size.width, height: size.height });
      await connect(page);
      await page.goto('/#/agents/schedules');
      await expect(scheduleRow(page, 'e2e-fit')).toBeVisible();
      await page.getByRole('button', { name: 'New schedule' }).click();
      const editor = page.getByRole('dialog', { name: 'New schedule' });
      await editor.getByRole('radiogroup', { name: 'Trigger' }).getByRole('radio', { name: 'event' }).click();
      await editor.getByRole('button', { name: 'Add filter row' }).click();
      await expect(editor.getByRole('textbox', { name: 'Filter key 1' })).toBeVisible();
      await noSidewaysScroll(page, `editor at ${size.width}`);
      await axeClean(page, `editor at ${size.width}`);
      await editor.screenshot({ path: path.join(SHOTS_09, `editor-event-${size.width}.jpg`), type: 'jpeg', quality: 70 });
      await editor.getByRole('button', { name: 'Close' }).click();
      // The blade asks before a changed draft is dropped.
      await page.getByRole('dialog', { name: 'Discard the schedule changes?' }).getByRole('button', { name: 'Discard' }).click();
      await expect(editor).toHaveCount(0);
      const card = page.getByRole('region', { name: 'Upcoming', exact: true });
      await expect(card.locator('[data-schedule="e2e-fit"]').first()).toBeVisible();
      await card.getByRole('radiogroup', { name: 'Upcoming view' }).getByRole('radio', { name: 'Week' }).click();
      await expect(card.getByRole('region', { name: 'Week calendar' }).locator('section')).toHaveCount(7);
      await noSidewaysScroll(page, `upcoming at ${size.width}`);
      await axeClean(page, `upcoming at ${size.width}`);
      await card.screenshot({ path: path.join(SHOTS_09, `upcoming-week-${size.width}.jpg`), type: 'jpeg', quality: 70 });
      await scheduleRow(page, 'e2e-fit').getByRole('button', { name: 'Duplicate e2e-fit' }).click();
      const dup = page.getByRole('dialog', { name: 'Duplicate e2e-fit' });
      const box = await dup.boundingBox();
      expect(box && box.x >= 0 && box.x + box.width <= size.width).toBe(true);
      await axeClean(page, `duplicate at ${size.width}`);
      await dup.getByRole('button', { name: 'Cancel' }).click();
      await page.goto('/#/agents/events');
      const row = page.getByRole('table', { name: 'Events' }).getByRole('row').filter({ hasText: 'custom.e2e-fit' }).first();
      await row.getByRole('button', { name: /^Open event custom\.e2e-fit/ }).click();
      const drawer = page.getByRole('dialog');
      await expect(drawer.getByLabel('Payload')).toContainText('"env": "prod"');
      // Measured once the drawer has slid in.
      await drawer.evaluate((el) => Promise.all(el.getAnimations({ subtree: true }).map((a) => a.finished)));
      const drawerBox = await drawer.boundingBox();
      expect(drawerBox && drawerBox.x >= 0 && drawerBox.x + drawerBox.width <= size.width).toBe(true);
      await noSidewaysScroll(page, `event drawer at ${size.width}`);
      await axeClean(page, `event drawer at ${size.width}`);
      await page.screenshot({ path: path.join(SHOTS_09, `events-${size.width}.jpg`), type: 'jpeg', quality: 70 });
    } finally {
      dropSchedule('e2e-fit');
    }
  });
}

// ---- SPEC-09 09-E: the agent editor's Scheduling section and the Overview's next runs say what the Schedules page says ----

/** The disabled agent whose fires are refused (as in 09-4). */
const idleAgent = () => {
  if (!ax('agent', 'list').includes('e2e-idle')) {
    fs.writeFileSync(path.join(ALPHA_DIR, 'e2e-idle.yaml'), 'id: e2e-idle\nname: e2e-idle\ndescription: Disabled to refuse its fires\nvendor: claude\n');
    ax('agent', 'create', 'e2e-idle.yaml');
  }
};

test.describe('09-E in Tokyo', () => {
  test.use({ timezoneId: 'Asia/Tokyo' });

  test('09-6: the agent editor\'s Scheduling section shows "Not firing" after a refused fire, the server\'s description and the next fire in your time and the schedule\'s clock', async ({ page }) => {
    test.setTimeout(150_000);
    const ids = ['e2e-idle-manual', 'e2e-idle-cron'];
    for (const id of ids) dropSchedule(id);
    idleAgent();
    ax('agent', 'enable', 'e2e-idle');
    storeSchedule({ id: 'e2e-idle-manual', agent: 'e2e-idle', trigger: { kind: 'manual' }, timezone: 'UTC', overlap: 'skip', missed: 'skip', prompt: 'idle' }, true);
    storeSchedule({ id: 'e2e-idle-cron', agent: 'e2e-idle', trigger: { kind: 'cron', expression: '0 9 * * *' }, timezone: 'Asia/Kolkata', overlap: 'queue', missed: 'skip', prompt: 'idle' }, true);
    ax('agent', 'disable', 'e2e-idle');
    try {
      fs.mkdirSync(SHOTS_09, { recursive: true });
      await connect(page);
      // A refused fire: the agent is disabled.
      await page.goto('/#/agents/schedules');
      const row = scheduleRow(page, 'e2e-idle-manual');
      await row.getByRole('button', { name: 'Run now e2e-idle-manual' }).click();
      await expect(row.getByText('Not firing', { exact: true })).toBeVisible();
      await expect(row.locator('[data-field="refused-detail"]')).toHaveText(/^Not firing: .*e2e-idle.*disabled.* — \S/);
      const editor = await openEditor(page, 'e2e-idle');
      await sectionOf(editor, 'Scheduling').click();
      const list = editor.getByRole('list', { name: 'Schedules of e2e-idle' });
      const manual = list.locator('[data-schedule="e2e-idle-manual"]');
      const cron = list.locator('[data-schedule="e2e-idle-cron"]');
      // The status the Schedules page shows, not "active".
      await expect(manual.getByText('Not firing', { exact: true })).toBeVisible();
      await expect(manual.locator('[data-field="refused-detail"]')).toHaveText(/^Not firing: .*e2e-idle.*disabled.* — \S/);
      await expect(manual).not.toContainText('Last fire refused');
      await expect(manual.getByText('active', { exact: true })).toHaveCount(0);
      // The server's description in words.
      const described = shownSchedule('e2e-idle-cron') as unknown as { description?: { text?: string } };
      await expect(cron.locator('[data-field="description"]')).toContainText('If a run is still going: queue this one');
      if (described.description?.text) await expect(cron.locator('[data-field="description"]')).toHaveText(described.description.text);
      // The next fire: your time (Tokyo) and the schedule's own clock.
      await expect(cron.locator('[data-field="next-fire"]')).toContainText('12:30');
      await expect(cron.locator('[data-field="next-fire"]')).toContainText('your time');
      await expect(cron.locator('[data-field="next-fire"]')).toContainText(/\d{4}-\d\d-\d\d 09:00 \+05:30 Asia\/Kolkata/);
      await expect(manual.locator('[data-field="next-fire"]')).toContainText('No fire time of its own');
      for (const width of [390, 1280]) {
        await page.setViewportSize({ width, height: width === 390 ? 844 : 900 });
        await expect(cron.locator('[data-field="next-fire"]')).toBeVisible();
        await noSidewaysScroll(page, `agent scheduling at ${width}`);
        await axeClean(page, `agent scheduling at ${width}`);
        await page.screenshot({ path: path.join(SHOTS_09, `agent-scheduling-${width}.jpg`), type: 'jpeg', quality: 70 });
      }
      // A failed read of a next fire is an error with Try again, never "no fire time".
      await page.route(TOOL, async (route) => {
        if (actionOf(route) === 'scheduleNext') return route.fulfill({ json: { text: 'orchestration: e2e refusal of scheduleNext', structuredContent: null, isError: true } });
        return route.continue();
      });
      // A fresh load: the next fires are read again, not taken from the store.
      await page.reload();
      const reopened = await openEditor(page, 'e2e-idle');
      await sectionOf(reopened, 'Scheduling').click();
      const failed = reopened.locator('[data-schedule="e2e-idle-cron"] [data-field="next-fire"]').getByRole('alert');
      await expect(failed).toContainText('e2e refusal of scheduleNext');
      await expect(failed.getByRole('button', { name: 'Try again' })).toBeVisible();
      await expect(reopened.locator('[data-schedule="e2e-idle-cron"]')).not.toContainText('No fire time of its own');
      await page.unrouteAll({ behavior: 'wait' });
    } finally {
      for (const id of ids) dropSchedule(id);
    }
  });

  test('09-7: the Overview\'s next scheduled runs show your time and the schedule\'s clock with its words; a failed read is an error with Try again', async ({ page }) => {
    test.setTimeout(150_000);
    dropSchedule('e2e-next');
    storeSchedule({ id: 'e2e-next', agent: 'e2e-writer', trigger: { kind: 'cron', expression: '0 9 * * *' }, timezone: 'Asia/Kolkata', overlap: 'queue', missed: 'skip', prompt: 'next' }, true);
    try {
      fs.mkdirSync(SHOTS_09, { recursive: true });
      await connect(page);
      await page.goto('/#/agents/overview');
      const card = page.getByRole('region', { name: 'Next scheduled runs', exact: true });
      const item = card.locator('[data-schedule="e2e-next"]').first();
      await expect(item).toContainText('12:30 your time');
      await expect(item).toContainText(/\d{4}-\d\d-\d\d 09:00 \+05:30 Asia\/Kolkata/);
      await expect(item).toContainText('If a run is still going: queue this one');
      await expect(item).toContainText(/(Mon|Tue|Wed|Thu|Fri|Sat|Sun) \d{1,2} [A-Z][a-z]{2}/);
      for (const size of WIDTHS) {
        await page.setViewportSize({ width: size.width, height: size.height });
        await expect(item).toBeVisible();
        await noSidewaysScroll(page, `overview next runs at ${size.width}`);
        await axeClean(page, `overview next runs at ${size.width}`);
        await card.screenshot({ path: path.join(SHOTS_09, `overview-next-runs-${size.width}.jpg`), type: 'jpeg', quality: 70 });
      }
      // A failed read is said with the server's text and Try again, never as no runs; an empty window says so.
      let answer: 'refuse' | 'empty' = 'refuse';
      await page.route(TOOL, async (route) => {
        if (actionOf(route) !== 'scheduleUpcoming') return route.continue();
        if (answer === 'refuse') return route.fulfill({ json: { text: 'orchestration: e2e refusal of scheduleUpcoming', structuredContent: null, isError: true } });
        return route.fulfill({ json: { text: '0 fire times', structuredContent: { from: 0, to: 1, entries: [], capped: false, cap: 500 }, isError: false } });
      });
      await page.reload();
      const failed = page.getByRole('region', { name: 'Next scheduled runs', exact: true }).getByRole('alert');
      await expect(failed).toContainText('The next scheduled runs could not be read');
      await expect(failed).toContainText('e2e refusal of scheduleUpcoming');
      await expect(page.getByRole('region', { name: 'Next scheduled runs', exact: true }).getByText('No enabled schedule fires')).toHaveCount(0);
      await page.screenshot({ path: path.join(SHOTS_09, 'overview-next-runs-error-1280.jpg'), type: 'jpeg', quality: 70 });
      answer = 'empty';
      await failed.getByRole('button', { name: 'Try again' }).click();
      await expect(page.getByRole('region', { name: 'Next scheduled runs', exact: true }).getByText('No enabled schedule fires in the next seven days.')).toBeVisible();
      await page.unrouteAll({ behavior: 'wait' });
    } finally {
      dropSchedule('e2e-next');
    }
  });
});

// ---- Review 09 round 1 ----

/** The arguments of every `scheduleUpcoming` request the page makes, in order, and how many have ended. */
const upcomingAsks = (page: Page) => {
  const asked: Record<string, unknown>[] & { ended: number } = Object.assign([], { ended: 0 });
  const isUpcoming = (request: Request) => TOOL.test(request.url())
    && (request.postDataJSON() as { arguments?: { action?: unknown } } | null)?.arguments?.action === 'scheduleUpcoming';
  page.on('request', (request) => {
    if (isUpcoming(request)) asked.push((request.postDataJSON() as { arguments: Record<string, unknown> }).arguments);
  });
  const ended = (request: Request) => { if (isUpcoming(request)) asked.ended += 1; };
  page.on('requestfinished', ended);
  page.on('requestfailed', ended);
  return asked;
};
/** Waits until no `scheduleUpcoming` read is in flight: a read asked while one is in flight shares it. */
const upcomingSettled = (asked: { length: number; ended: number }) => expect.poll(() => asked.ended === asked.length, { timeout: 10_000 }).toBe(true);
/** How many `scheduleUpcoming` reads the page's stored cache snapshot holds. */
const storedUpcomingReads = (page: Page) => page.evaluate(() => {
  let count = 0;
  for (const storage of [window.localStorage, window.sessionStorage]) {
    for (let i = 0; i < storage.length; i++) {
      const key = storage.key(i) ?? '';
      if (!key.startsWith('ax-admin:cache:')) continue;
      const rows = (JSON.parse(storage.getItem(key) ?? '{}') as { rows?: { args?: { action?: unknown } }[] }).rows ?? [];
      count += rows.filter((row) => row.args?.action === 'scheduleUpcoming').length;
    }
  }
  return count;
});

test.describe('review 09 in Tokyo', () => {
  test.use({ timezoneId: 'Asia/Tokyo' });

  test('review 09-2 findings 1 to 4: one upcoming read that the minute refresh, a page shown again and a tab shown again ask again; no passed time; the list and the week agree, a midnight fire included', async ({ page }) => {
    test.setTimeout(120_000);
    const ids = ['e2e-window', 'e2e-midnight'];
    for (const id of ids) dropSchedule(id);
    storeSchedule({ id: 'e2e-window', agent: 'e2e-writer', trigger: { kind: 'cron', expression: '0 * * * *' }, timezone: 'UTC', overlap: 'skip', missed: 'skip', prompt: 'window' }, true);
    // Midnight in your zone: the fire at the end of the seventh day (the midnight that starts the eighth) is in neither view.
    storeSchedule({ id: 'e2e-midnight', agent: 'e2e-writer', trigger: { kind: 'cron', expression: '0 0 * * *' }, timezone: 'Asia/Tokyo', overlap: 'skip', missed: 'skip', prompt: 'midnight' }, true);
    try {
      await page.clock.install({ time: Date.now() });
      const asked = upcomingAsks(page);
      await connect(page);
      await page.evaluate(() => { window.location.hash = '#/agents/schedules'; });
      const card = page.getByRole('region', { name: 'Upcoming', exact: true });
      const list = card.getByRole('region', { name: 'Upcoming times' });
      await expect(list.locator('[data-schedule="e2e-window"]').first()).toBeVisible();
      // One stable read: the server's default window (now to seven days later), never a window per minute.
      expect(asked.length).toBeGreaterThan(0);
      for (const args of asked) expect(args, 'scheduleUpcoming asks without from or to').toEqual({ action: 'scheduleUpcoming' });
      // The midnight fires of days two to seven; not today's (passed), not the eighth day's.
      await expect(list.locator('[data-schedule="e2e-midnight"]')).toHaveCount(6);
      // No time before now is listed.
      const now = await page.evaluate(() => Date.now());
      const firstShown = await list.locator('[data-schedule="e2e-window"] .mono.hint').first().getAttribute('title');
      expect(Date.parse(String(firstShown))).toBeGreaterThanOrEqual(now - 60_000);
      // The week: seven days from today, the same midnight fires as the list.
      await card.getByRole('radiogroup', { name: 'Upcoming view' }).getByRole('radio', { name: 'Week' }).click();
      const week = card.getByRole('region', { name: 'Week calendar' });
      await expect(week.locator('section')).toHaveCount(7);
      await expect(week.locator('[data-schedule="e2e-midnight"]')).toHaveCount(6);
      const today = await page.evaluate(() => new Date().toLocaleDateString('en-GB', { weekday: 'short', day: 'numeric', month: 'short', timeZone: 'Asia/Tokyo' }));
      const [weekday, day, month] = today.replace(',', '').split(' ');
      await expect(week.locator('section').first().locator('h3')).toHaveText(`${weekday} ${day} ${month}`);
      await card.getByRole('radiogroup', { name: 'Upcoming view' }).getByRole('radio', { name: 'List' }).click();
      // The minute refresh asks the same read again; the list stays on screen.
      await upcomingSettled(asked);
      let count = asked.length;
      await page.clock.fastForward('01:00');
      await expect.poll(() => asked.length, { timeout: 10_000 }).toBeGreaterThan(count);
      await expect(list.locator('[data-schedule="e2e-window"]').first()).toBeVisible();
      // The Overview (the Schedules page stays mounted, hidden), then back: shown again, it asks again.
      await page.evaluate(() => { window.location.hash = '#/agents/overview'; });
      await expect(page.getByRole('region', { name: 'Next scheduled runs', exact: true }).locator('[data-schedule]').first()).toBeVisible();
      await upcomingSettled(asked);
      count = asked.length;
      await page.evaluate(() => { window.location.hash = '#/agents/schedules'; });
      await expect.poll(() => asked.length, { timeout: 10_000 }).toBeGreaterThan(count);
      // The tab shown again asks again.
      await upcomingSettled(asked);
      count = asked.length;
      await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
      await expect.poll(() => asked.length, { timeout: 10_000 }).toBeGreaterThan(count);
      // An hour of refreshes keeps one read in the cache, not one per minute.
      await upcomingSettled(asked);
      count = asked.length;
      await page.clock.fastForward('01:00:00');
      await expect.poll(() => asked.length, { timeout: 10_000 }).toBeGreaterThan(count);
      await upcomingSettled(asked);
      expect(await storedUpcomingReads(page)).toBeLessThanOrEqual(1);
      for (const args of asked) expect(args).toEqual({ action: 'scheduleUpcoming' });
      // A failed refresh is said, with Try again; the old list is not shown as current.
      await page.route(TOOL, async (route) => (actionOf(route) === 'scheduleUpcoming' ? route.abort() : route.continue()));
      await page.clock.fastForward('01:00');
      await expect(card.getByRole('alert')).toContainText('could not be reached for the upcoming times');
      await expect(card.getByRole('alert').getByRole('button', { name: 'Try again' })).toBeVisible();
      await expect(list).toHaveCount(0);
      await page.unrouteAll({ behavior: 'wait' });
    } finally {
      for (const id of ids) dropSchedule(id);
    }
  });
});

test('review 09-1 finding 3: a fire held back by a cooldown is a neutral note in the drawer, and the status stays active', async ({ page }) => {
  test.setTimeout(90_000);
  dropSchedule('e2e-held');
  storeSchedule({ id: 'e2e-held', agent: 'e2e-writer', trigger: { kind: 'manual' }, timezone: 'UTC', overlap: 'skip', missed: 'skip', prompt: 'held' }, true);
  try {
    // The answer as the server gives it, with the last fire held back by a cooldown.
    await page.route(TOOL, async (route) => {
      if (actionOf(route) !== 'schedules') return route.continue();
      const response = await route.fetch();
      const json = await response.json() as { structuredContent?: { schedules?: { schedule?: { id?: string }; lastFire?: unknown }[] } };
      for (const entry of json.structuredContent?.schedules ?? []) {
        if (entry.schedule?.id === 'e2e-held') entry.lastFire = { at: Date.now() - 60_000, outcome: 'cooldown', reason: 'inside the cooldown of 600 seconds', runId: null };
      }
      return route.fulfill({ response, json });
    });
    await connect(page);
    await page.goto('/#/agents/schedules');
    const row = scheduleRow(page, 'e2e-held');
    await expect(row).toContainText('active');
    await expect(row).not.toContainText('Not firing');
    await expect(row).not.toContainText('held back');
    await row.getByRole('button', { name: 'Open e2e-held' }).click();
    const last = page.getByRole('dialog', { name: 'e2e-held' }).getByRole('region', { name: 'Last fire of e2e-held' });
    await expect(last).toContainText('Last fire held back by cooldown: inside the cooldown of 600 seconds');
    await expect(last.locator('.orch-error')).toHaveCount(0);
    await axeClean(page, 'held back drawer at 1280');
    await page.unrouteAll({ behavior: 'wait' });
  } finally {
    dropSchedule('e2e-held');
  }
});

test('review 09-1 finding 6: an event schedule stored with a type that is no longer accepted says so, never custom.<it>', async ({ page }) => {
  test.setTimeout(90_000);
  dropSchedule('e2e-legacy');
  storeSchedule({ id: 'e2e-legacy', agent: 'e2e-writer', trigger: { kind: 'event', eventType: 'custom.deploy' }, timezone: 'UTC', overlap: 'skip', missed: 'skip', prompt: 'legacy' });
  try {
    // A record stored before custom.<name> was required: its type is a bare `deploy`.
    await page.route(TOOL, async (route) => {
      if (actionOf(route) !== 'schedules') return route.continue();
      const response = await route.fetch();
      const json = await response.json() as { structuredContent?: { schedules?: { schedule?: { id?: string; trigger?: Record<string, unknown> } }[] } };
      for (const entry of json.structuredContent?.schedules ?? []) if (entry.schedule?.id === 'e2e-legacy' && entry.schedule.trigger) entry.schedule.trigger.eventType = 'deploy';
      return route.fulfill({ response, json });
    });
    await connect(page);
    await page.goto('/#/agents/schedules');
    await scheduleRow(page, 'e2e-legacy').getByRole('button', { name: 'Edit e2e-legacy' }).click();
    const editor = page.getByRole('dialog', { name: 'Edit e2e-legacy' });
    await expect(editor.getByRole('combobox', { name: 'Event type' })).toHaveValue('deploy');
    await expect(editor.getByText('The stored type deploy is no longer accepted: change it to one of the types ax records or to custom.<name>.')).toBeVisible();
    await expect(editor.getByText('The type is custom.deploy')).toHaveCount(0);
    await expect(editor.getByRole('button', { name: 'Check and preview' })).toBeDisabled();
    await axeClean(page, 'legacy event type at 1280');
    await page.unrouteAll({ behavior: 'wait' });
  } finally {
    dropSchedule('e2e-legacy');
  }
});

test('review 09-1 finding 8: an edit while Check and preview is in flight keeps Save off until the form is checked again', async ({ page }) => {
  test.setTimeout(90_000);
  let release: () => void = () => {};
  const held = new Promise<void>((resolve) => { release = resolve; });
  let previews = 0;
  await page.route(TOOL, async (route) => {
    if (actionOf(route) !== 'schedulePreview') return route.continue();
    previews += 1;
    if (previews === 1) await held;
    return route.continue();
  });
  await connect(page);
  await page.goto('/#/agents/schedules');
  await page.getByRole('button', { name: 'New schedule' }).click();
  const editor = page.getByRole('dialog', { name: 'New schedule' });
  await editor.getByRole('textbox', { name: 'Id' }).fill('e2e-late');
  await editor.getByRole('combobox', { name: 'Agent' }).selectOption('e2e-writer');
  await editor.getByRole('button', { name: 'Check and preview' }).click();
  await expect.poll(() => previews).toBe(1);
  // The form changes while the check is out; its late answer is for the old form.
  await editor.getByRole('button', { name: 'Every hour' }).click();
  release();
  await expect(editor.getByRole('button', { name: 'Check and preview' })).toBeEnabled();
  await expect(editor.getByRole('region', { name: 'Preview' })).toHaveCount(0);
  await expect(editor.getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
  // Checked again, the form can be saved.
  await editor.getByRole('button', { name: 'Check and preview' }).click();
  await expect(editor.getByRole('region', { name: 'Preview' })).toBeVisible();
  await expect(editor.getByRole('button', { name: 'Save', exact: true })).toBeEnabled();
  await page.unrouteAll({ behavior: 'wait' });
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

test('review 09-7: an open event detail follows the event once the scheduler handles it', async ({ page }) => {
  test.setTimeout(180_000);
  dropSchedule('e2e-on-y');
  storeSchedule({ id: 'e2e-on-y', agent: 'e2e-writer', trigger: { kind: 'event', eventType: 'custom.e2e-y' }, timezone: 'UTC', overlap: 'skip', missed: 'skip', prompt: 'on y' }, true);
  try {
    const event = JSON.parse(ax('event', 'emit', 'custom.e2e-y', '--source', 'e2e-ci', '--json')) as { id: string };
    await expect.poll(() => {
      const found = (JSON.parse(ax('event', 'list', '--type', 'custom.e2e-y', '--json')) as { id: string; outcomeSummary: string }[]).find((e) => e.id === event.id);
      return found?.outcomeSummary ?? '';
    }, { timeout: 60_000 }).toBe('1 schedule: 1 started');
    // The first read of the detail is the event as it was before the scheduler handled it; later reads are real.
    let first = true;
    await page.route(TOOL, async (route) => {
      if (actionOf(route) !== 'event' || !first) return route.continue();
      first = false;
      const real = await (await route.fetch()).json() as { structuredContent: Record<string, unknown> };
      const before = { ...real.structuredContent, processed: false,
        rows: (real.structuredContent.rows as Record<string, unknown>[]).map((row) => ({ ...row, outcome: 'waiting', reason: '', runId: null, recorded: false })) };
      await route.fulfill({ json: { ...real, structuredContent: before } });
    });
    await connect(page);
    await page.goto('/#/agents/events');
    const filters = page.getByRole('form', { name: 'Filter events' });
    await filters.getByRole('textbox', { name: 'Type' }).fill('custom.e2e-y');
    await filters.getByRole('button', { name: 'Apply filters' }).click();
    const row = page.getByRole('table', { name: 'Events' }).getByRole('row').filter({ hasText: 'custom.e2e-y' }).first();
    await row.getByRole('button', { name: /^Open event custom\.e2e-y/ }).click();
    const schedule = page.getByRole('dialog').getByRole('region', { name: 'Listening schedules' }).locator('[data-schedule="e2e-on-y"]');
    await expect(schedule).not.toContainText('started');
    // The open drawer reads the event again by itself: the run shows without closing it.
    await expect(schedule).toContainText('started', { timeout: 30_000 });
    await expect(schedule.getByRole('link', { name: /^run / })).toBeVisible();
    await page.unrouteAll({ behavior: 'wait' });
  } finally {
    dropSchedule('e2e-on-y');
  }
});

test('review 09-8: an open schedule drawer and the agent editor read the schedule again; a paused drawer lists no fire times', async ({ page }) => {
  test.setTimeout(180_000);
  dropSchedule('e2e-on-z');
  dropSchedule('e2e-z-paused');
  storeSchedule({ id: 'e2e-on-z', agent: 'e2e-writer', trigger: { kind: 'event', eventType: 'custom.e2e-z' }, timezone: 'UTC', overlap: 'skip', missed: 'skip', prompt: 'on z' }, true);
  storeSchedule({ id: 'e2e-z-paused', agent: 'e2e-writer', trigger: { kind: 'cron', expression: '0 9 * * *' }, timezone: 'UTC', overlap: 'skip', missed: 'skip', prompt: 'paused' });
  try {
    const event = JSON.parse(ax('event', 'emit', 'custom.e2e-z', '--source', 'e2e-ci', '--json')) as { id: string };
    await expect.poll(() => {
      const found = (JSON.parse(ax('event', 'list', '--type', 'custom.e2e-z', '--json')) as { id: string; outcomeSummary: string }[]).find((e) => e.id === event.id);
      return found?.outcomeSummary ?? '';
    }, { timeout: 60_000 }).toBe('1 schedule: 1 started');
    // The first reads are as before the run started: no history, and a status the agent editor must replace.
    let firstHistory = true;
    let firstSchedules = true;
    let armed = false;
    let nextReads = 0;
    await page.route(TOOL, async (route) => {
      const action = actionOf(route);
      if (action === 'scheduleNext' && JSON.stringify(route.request().postDataJSON()).includes('e2e-z-paused')) nextReads += 1;
      if (action === 'scheduleHistory' && firstHistory) {
        firstHistory = false;
        const real = await (await route.fetch()).json() as { structuredContent: Record<string, unknown> };
        return route.fulfill({ json: { ...real, structuredContent: { ...real.structuredContent, runs: [] } } });
      }
      if (action === 'schedules' && firstSchedules && armed) {
        firstSchedules = false;
        const response = await route.fetch();
        const json = await response.json() as { structuredContent?: { schedules?: { schedule?: { id?: string }; lastFire?: unknown }[] } };
        for (const entry of json.structuredContent?.schedules ?? []) {
          if (entry.schedule?.id === 'e2e-on-z') entry.lastFire = { at: Date.now() - 60_000, outcome: 'refused', reason: 'e2e stale read', runId: null };
        }
        return route.fulfill({ response, json });
      }
      return route.continue();
    });
    await connect(page);
    // F2: the agent editor's schedule list reads the schedules again: the stale status goes.
    const editor = await openEditor(page, 'e2e-writer');
    armed = true;
    await sectionOf(editor, 'Scheduling').click();
    const mine = editor.getByRole('list', { name: 'Schedules of e2e-writer' }).locator('[data-schedule="e2e-on-z"]');
    await expect(mine).toContainText('Not firing');
    await expect(mine).not.toContainText('Not firing', { timeout: 40_000 });
    await page.keyboard.press('Escape');
    await expect(editor).toBeHidden();
    await page.goto('/#/agents/schedules');
    await scheduleRow(page, 'e2e-on-z').getByRole('button', { name: 'Open e2e-on-z' }).click();
    const history = page.getByRole('dialog', { name: 'e2e-on-z' }).getByRole('region', { name: 'History of e2e-on-z' });
    await expect(history).toContainText('This schedule has started no run yet.');
    // F1: the open drawer reads the history again by itself.
    await expect(history.getByRole('link', { name: /^run / })).toBeVisible({ timeout: 40_000 });
    await page.keyboard.press('Escape');
    // F5: a paused schedule's drawer says it does not fire, and never asks for its next times.
    await scheduleRow(page, 'e2e-z-paused').getByRole('button', { name: 'Open e2e-z-paused' }).click();
    const next = page.getByRole('dialog', { name: 'e2e-z-paused' }).getByRole('region', { name: 'Next fire times of e2e-z-paused' });
    await expect(next).toContainText('Paused: it does not fire until it is resumed.');
    await page.waitForTimeout(1_000);
    expect(nextReads).toBe(0);
    await page.keyboard.press('Escape');
    await page.unrouteAll({ behavior: 'wait' });
  } finally {
    dropSchedule('e2e-on-z');
    dropSchedule('e2e-z-paused');
  }
});

test('review 09-12: a schedule with no fire time left is finished, and an overdue next run is marked', async ({ page }) => {
  test.setTimeout(90_000);
  dropSchedule('e2e-ended');
  dropSchedule('e2e-late');
  dropSchedule('e2e-unplanned');
  storeSchedule({ id: 'e2e-unplanned', agent: 'e2e-writer', trigger: { kind: 'cron', expression: '0 9 * * *' }, timezone: 'UTC', overlap: 'skip', missed: 'skip', prompt: 'unplanned' }, true);
  storeSchedule({ id: 'e2e-ended', agent: 'e2e-writer', trigger: { kind: 'cron', expression: '0 9 * * *' }, timezone: 'UTC', overlap: 'skip', missed: 'skip', prompt: 'ended' }, true);
  storeSchedule({ id: 'e2e-late', agent: 'e2e-writer', trigger: { kind: 'cron', expression: '0 9 * * *' }, timezone: 'UTC', overlap: 'skip', missed: 'runOnce', prompt: 'late' }, true);
  try {
    // The server's answer as it is once e2e-ended has no fire time left and e2e-late's time passed without a fire.
    await page.route(TOOL, async (route) => {
      if (actionOf(route) !== 'schedules') return route.continue();
      const response = await route.fetch();
      const json = await response.json() as { structuredContent?: { schedules?: { schedule?: { id?: string; endAt?: unknown }; nextRunAt?: unknown; nextFire?: unknown; nextFireError?: unknown }[] } };
      for (const entry of json.structuredContent?.schedules ?? []) {
        if (entry.schedule?.id === 'e2e-ended') { entry.nextRunAt = null; entry.nextFire = null; entry.schedule.endAt = Date.now() - 86_400_000; }
        if (entry.schedule?.id === 'e2e-late') entry.nextFire = { at: Date.now() - 3_600_000, overdue: true };
        if (entry.schedule?.id === 'e2e-unplanned') { entry.nextFire = null; entry.nextFireError = 'invalid definition: timezone "Mars/Olympus" is not known'; }
      }
      return route.fulfill({ response, json });
    });
    await connect(page);
    await page.goto('/#/agents/schedules');
    const ended = scheduleRow(page, 'e2e-ended');
    await expect(ended.getByText('finished', { exact: true })).toBeVisible();
    await expect(ended.locator('[data-field="finished-detail"]')).toContainText('No fire time left');
    await expect(ended).not.toContainText('active');
    const late = scheduleRow(page, 'e2e-late');
    await expect(late.getByText('active', { exact: true })).toBeVisible();
    const mark = late.locator('[data-field="next-run-overdue"]');
    await expect(mark).toHaveText('(overdue)');
    await expect(mark).toHaveAttribute('title', 'overdue: passed without a fire; the scheduler fires it on its next pass once it runs');
    // Review 09-13: a schedule whose next fire cannot be worked out is not finished; it says why it does not fire.
    const unplanned = scheduleRow(page, 'e2e-unplanned');
    await expect(unplanned.getByText('Not firing', { exact: true })).toBeVisible();
    await expect(unplanned).not.toContainText('finished');
    await expect(unplanned.locator('[data-field="planning-detail"]')).toHaveText('Not firing: its next fire time cannot be worked out: invalid definition: timezone "Mars/Olympus" is not known — fix the schedule or pause it');
    await axeClean(page, 'finished and overdue rows at 1280');
    await page.unrouteAll({ behavior: 'wait' });
  } finally {
    dropSchedule('e2e-ended');
    dropSchedule('e2e-late');
    dropSchedule('e2e-unplanned');
  }
});

test('review 09-14: a schedule that cannot be planned is named on Upcoming and Overview; the others stay listed', async ({ page }) => {
  test.setTimeout(90_000);
  dropSchedule('e2e-listed');
  storeSchedule({ id: 'e2e-listed', agent: 'e2e-writer', trigger: { kind: 'cron', expression: '0 9 * * *' }, timezone: 'UTC', overlap: 'skip', missed: 'skip', prompt: 'listed' }, true);
  const note = 'e2e-broken: its next fire time cannot be worked out: invalid definition: timezone "Mars/Olympus" is not known';
  try {
    // The server's answer as it is when one stored schedule cannot be planned any more.
    await page.route(TOOL, async (route) => {
      if (actionOf(route) !== 'scheduleUpcoming') return route.continue();
      const response = await route.fetch();
      const json = await response.json() as { structuredContent?: Record<string, unknown> };
      if (json.structuredContent) json.structuredContent.unplanned = [{ scheduleId: 'e2e-broken', error: 'invalid definition: timezone "Mars/Olympus" is not known' }];
      return route.fulfill({ response, json });
    });
    await connect(page);
    await page.goto('/#/agents/schedules');
    const card = page.getByRole('region', { name: 'Upcoming', exact: true });
    await expect(card.locator('[data-field="unplanned"]')).toContainText(note);
    await expect(card.getByRole('region', { name: 'Upcoming times' })).toContainText('e2e-listed');
    await page.goto('/#/agents/overview');
    const next = page.getByRole('region', { name: 'Next scheduled runs', exact: true });
    await expect(next.locator('[data-field="unplanned"]')).toContainText(note);
    await expect(next).toContainText('e2e-listed');
    await axeClean(page, 'unplanned note on the overview at 1280');
    await page.unrouteAll({ behavior: 'wait' });
  } finally {
    dropSchedule('e2e-listed');
  }
});

// ---- After-phase fix batch of phase 10 ----

test('fix 10-A1: the command palette leaves the focus on the page it opened, or gives it back to what opened it, never on <body>', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await connect(page);
  await page.goto('/#/agents/overview');
  await expect(page.locator('[data-field="readiness.module"]')).toBeVisible({ timeout: 15_000 });
  const palette = page.getByRole('dialog', { name: 'Command palette' });
  const search = page.getByRole('combobox', { name: 'Search commands' }).or(page.getByLabel('Search commands'));
  const opener = page.locator('button.top-search');
  const onBody = () => page.evaluate(() => document.activeElement === null || document.activeElement === document.body);

  // Escape gives the focus back to the button that opened it.
  await opener.focus();
  await page.keyboard.press('Enter');
  await expect(palette).toBeVisible();
  await expect(search).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(palette).toHaveCount(0);
  await expect(opener).toBeFocused();

  // So does Cmd+K from a link: Escape returns to that link.
  const link = nav(page).getByRole('link', { name: 'Runs', exact: true });
  await link.focus();
  await page.keyboard.press('ControlOrMeta+k');
  await expect(palette).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(palette).toHaveCount(0);
  await expect(link).toBeFocused();

  // A page chosen by keyboard: the focus is on that page's main content, as after any page change.
  await page.keyboard.press('ControlOrMeta+k');
  await search.fill('Events');
  await page.keyboard.press('Enter');
  await expect(page).toHaveURL(/#\/agents\/events$/);
  await expect(palette).toHaveCount(0);
  await expect(page.locator('#main-content')).toBeFocused();
  expect(await onBody()).toBe(false);

  // A command that stays on the page gives the focus back to what opened the palette.
  await opener.focus();
  await page.keyboard.press('ControlOrMeta+k');
  await search.fill('Accent: Graphite');
  await page.keyboard.press('Enter');
  await expect(palette).toHaveCount(0);
  await expect(page.locator('html')).toHaveAttribute('data-accent', 'graphite');
  await expect(opener).toBeFocused();

  // The palette opened while nothing had the focus: the main content takes it, not <body>.
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  expect(await onBody()).toBe(true);
  await page.keyboard.press('ControlOrMeta+k');
  await search.fill('Accent: Lime');
  await page.keyboard.press('Enter');
  await expect(palette).toHaveCount(0);
  await expect(page.locator('#main-content')).toBeFocused();
});

/**
 * Every colour on the selected row of an option list, measured as the browser draws it, against what
 * is behind it: text (4.5:1, WCAG 1.4.3), icons and the selection border and outline (3:1, WCAG 1.4.11,
 * the border also against the panel around the row).
 */
async function selectedRowContrast(page: Page): Promise<{ what: string; ratio: number; need: number }[]> {
  return page.locator('.admin-row.admin-row--selected').first().evaluate((row) => {
    const ctx = document.createElement('canvas').getContext('2d')!;
    const rgba = (css: string): number[] => {
      ctx.clearRect(0, 0, 1, 1);
      ctx.fillStyle = css;
      ctx.fillRect(0, 0, 1, 1);
      return [...ctx.getImageData(0, 0, 1, 1).data];
    };
    const over = (top: number[], under: number[]): number[] => {
      const a = (top[3] ?? 255) / 255;
      return [0, 1, 2].map((i) => Math.round((top[i] ?? 0) * a + (under[i] ?? 0) * (1 - a))).concat(255);
    };
    // The colour behind `el`: its own background and those of its ancestors, painted from the first opaque one up.
    const behind = (el: Element | null): number[] => {
      const layers: number[][] = [];
      for (let at = el; at; at = at.parentElement) {
        const bg = rgba(getComputedStyle(at).backgroundColor);
        if (bg[3] === 0) continue;
        layers.push(bg);
        if (bg[3] === 255) break;
      }
      return layers.reverse().reduce((under, top) => over(top, under), [255, 255, 255, 255]);
    };
    const lum = (c: number[]) => {
      const [r = 0, g = 0, b = 0] = c.slice(0, 3).map((v) => { const x = v / 255; return x <= 0.03928 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4; });
      return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    };
    const ratio = (fg: number[], bg: number[]) => {
      const [a, b] = [lum(over(fg, bg)), lum(bg)];
      return Math.round(((Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05)) * 100) / 100;
    };
    const name = (el: Element) => `${el.tagName.toLowerCase()}.${[...el.classList].join('.')}${el.textContent?.trim() ? ` "${el.textContent.trim().slice(0, 24)}"` : ''}`;
    const out: { what: string; ratio: number; need: number }[] = [];
    const rowBg = behind(row);
    const around = behind(row.parentElement);
    const texts = [row, ...row.querySelectorAll('*')].filter((el) => [...el.childNodes].some((n) => n.nodeType === Node.TEXT_NODE && n.textContent?.trim()));
    for (const el of texts) out.push({ what: `text ${name(el)}`, ratio: ratio(rgba(getComputedStyle(el).color), behind(el)), need: 4.5 });
    for (const el of row.querySelectorAll('.codicon')) out.push({ what: `icon ${name(el)}`, ratio: ratio(rgba(getComputedStyle(el).color), behind(el)), need: 3 });
    const style = getComputedStyle(row);
    out.push({ what: 'border against the row', ratio: ratio(rgba(style.borderTopColor), rowBg), need: 3 });
    out.push({ what: 'border against the panel', ratio: ratio(rgba(style.borderTopColor), around), need: 3 });
    out.push({ what: 'outline against the row', ratio: ratio(rgba(style.outlineColor), rowBg), need: 3 });
    return out;
  });
}

test('fix 10-A4: every text, icon and the border of a selected option list row meet AA, in light and dark, with every accent', async ({ page }) => {
  test.setTimeout(180_000);
  await page.setViewportSize({ width: 1280, height: 900 });
  await connect(page);
  const accents = ['lime', 'vscode', 'cursor', 'graphite', 'steel', 'sand'];
  const below: string[] = [];
  const lowest: Record<string, number> = {};
  for (const theme of ['dark', 'light']) {
    for (const accent of accents) {
      await page.evaluate(([t, a]) => { window.localStorage.setItem('ax-admin:theme', t ?? ''); window.localStorage.setItem('ax-admin:accent', a ?? ''); }, [theme, accent]);
      await page.goto('/#/agents/overview');
      await page.reload();
      await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
      await expect(page.locator('html')).toHaveAttribute('data-accent', accent);
      await page.getByRole('button', { name: 'Connections', exact: true }).click();
      const dialog = page.getByRole('dialog', { name: 'Connections' });
      await expect(dialog.getByRole('listbox', { name: 'Saved connections' }).getByRole('option', { selected: true })).toHaveCount(1);
      // Out of the way: a hovered row is drawn the same, but the pointer should not decide it.
      await page.mouse.move(0, 0);
      for (const entry of await selectedRowContrast(page)) {
        const key = `${theme}/${accent}: ${entry.what}`;
        lowest[`${theme} ${entry.what.split(' ')[0]}`] = Math.min(lowest[`${theme} ${entry.what.split(' ')[0]}`] ?? Infinity, entry.ratio);
        if (entry.ratio < entry.need) below.push(`${key} is ${entry.ratio}:1, needs ${entry.need}:1`);
      }
      await page.keyboard.press('Escape');
      await expect(dialog).toHaveCount(0);
    }
  }
  console.log(`fix 10-A4 lowest ratios: ${JSON.stringify(lowest)}`);
  expect(below).toEqual([]);
});

test('11-A: Budgets shows each limit with its kind, used and remaining, the cost per agent, and limits that cannot be read', async ({ page }) => {
  ax('run', 'budget', '--max-runs-per-day', '500', '--max-cost-per-day', '100', '--per-run-default', '2');
  try {
    await connect(page);
    await page.goto('/#/agents/budgets');
    // Each limit is a tile in the "Limit use" group: what it binds, used of its limit with a bar, and its kind.
    const use = page.getByRole('group', { name: 'Limit use' });
    const runsRow = use.locator('.stat-tile').filter({ hasText: 'runs per UTC day' });
    await expect(runsRow).toContainText('hard');
    await expect(runsRow).toContainText(/\d+ of 500/);
    const money = use.locator('.stat-tile').filter({ hasText: 'cost per UTC day' });
    await expect(money).toContainText('hard');
    await expect(money).toContainText(/\$\d+\.\d\d of \$100\.00/);
    await expect(use.locator('.stat-tile').filter({ hasText: 'per-run cost cap (post-hoc)' })).toContainText('estimate');
    await expect(runsRow.getByRole('meter')).toBeVisible();
    // The limit set by `ax run budget` is listed with its per-run default.
    const limits = page.getByRole('table', { name: 'Limits' });
    await expect(limits.getByRole('row').filter({ hasText: 'project, per UTC day' })).toContainText('$2.00');
    // Each agent's cost is a known amount or said as unknown, never an unknown shown as $0.00.
    const agents = page.getByRole('table', { name: 'Cost per agent' });
    await expect(agents).toBeVisible();
    for (const cell of await agents.locator('tbody td').allTextContents()) {
      expect(cell).not.toMatch(/^unknown \(0/);
    }
    await noSidewaysScroll(page, 'budgets 11-A');
    await axeClean(page, 'budgets 11-A');
    await page.screenshot({ path: path.join(SHOTS, 'budgets-use-1280.jpg'), fullPage: true, type: 'jpeg', quality: 70 });
    // Limits that cannot be parsed: the file, the stored text and the error, and a way to clear them.
    await page.route(TOOL, async (route) => {
      if (actionOf(route) === 'limits') {
        await route.fulfill({ json: { text: 'unreadable', isError: false, structuredContent: {
          source: 'unreadable', limits: [], errors: [{ file: 'ax.json', raw: 'not json', error: 'expected value at line 1 column 1' }],
          usage: [], agents: [],
        } } });
      } else await route.continue();
    });
    await page.reload();
    const alert = page.getByRole('main').locator('[data-field="budget-unreadable"]');
    await expect(alert).toContainText('The limits in ax.json cannot be read (expected value at line 1 column 1)');
    await expect(alert).toContainText('not json');
    await expect(page.getByRole('button', { name: 'Clear the project limits and what cannot be read in ax.json' })).toBeVisible();
    await axeClean(page, 'budgets unreadable');
  } finally {
    ax('run', 'budget', '--clear');
  }
});

/** The targets of the stored limits, as the CLI reads them. */
const budgetTargets = (): string[] => (JSON.parse(ax('run', 'budget', '--json')) as { limits?: { target?: string | null }[] }).limits?.map((limit) => String(limit.target ?? '')) ?? [];

// SPEC-11 U3, scenario 5: a scoped limit is added, changed and removed on the Budgets page; a refusal is in the server's words.
test('a-11-B: Budgets adds, changes and removes a weekly agent limit; a refused change shows the server text; a failed read is an error', async ({ page }) => {
  try {
    await connect(page);
    await page.goto('/#/agents/budgets');
    const card = page.getByRole('main').locator('[data-field="budget-limits"]');
    await expect(card).toBeVisible();
    await expect(page.getByRole('main')).not.toContainText('not available yet');
    // Add: an agent limit per ISO week.
    // The editor is a blade over the page; its Add and Save buttons are in the blade's footer.
    await page.getByRole('button', { name: 'Add a limit', exact: true }).click();
    const blade = page.getByTestId('budget-limit-blade');
    const editor = blade.locator('[data-field="budget-limit-editor"]');
    await editor.getByRole('combobox', { name: 'Scope' }).selectOption('agent');
    // Without its target the form says what is missing and cannot be sent.
    await editor.getByRole('textbox', { name: 'Cost (USD)' }).fill('5');
    await expect(editor.getByRole('alert')).toContainText('An agent limit names the agent.');
    await expect(blade.getByRole('button', { name: 'Add limit' })).toBeDisabled();
    await editor.getByRole('textbox', { name: 'Target' }).fill('e2e-reviewer');
    await editor.getByRole('combobox', { name: 'Period' }).selectOption('week');
    await editor.getByRole('textbox', { name: 'Per-run default (USD)' }).fill('1');
    await noSidewaysScroll(page, 'budgets 11-B editor');
    await axeClean(page, 'budgets 11-B editor');
    await blade.getByRole('button', { name: 'Add limit' }).click();
    const add = page.getByRole('dialog', { name: /^Add the limit/ });
    await expect(add).toContainText('Add the limit agent e2e-reviewer, per ISO week (UTC)?');
    await add.getByRole('button', { name: 'Add limit' }).click();
    const limits = card.getByRole('table', { name: 'Limits' });
    const row = limits.getByRole('row').filter({ hasText: 'agent e2e-reviewer' });
    await expect(row).toContainText('$5.00');
    await expect(row).toContainText('$1.00');
    await expect(row).toContainText('ax.json');
    // Its use is listed with its kind.
    await expect(blade).toHaveCount(0);
    const use = page.getByRole('group', { name: 'Limit use' });
    await expect(use.locator('.stat-tile').filter({ hasText: 'agent e2e-reviewer: cost per ISO week (UTC)' })).toContainText('hard');
    // The CLI reads the same limit.
    expect(budgetTargets()).toContain('e2e-reviewer');
    // Change: the scope, target and period stay; the amount changes.
    await row.getByRole('button', { name: /^Change agent e2e-reviewer/ }).click();
    await expect(editor.getByRole('combobox', { name: 'Scope' })).toBeDisabled();
    await editor.getByRole('textbox', { name: 'Cost (USD)' }).fill('7.5');
    await blade.getByRole('button', { name: 'Save limit' }).click();
    await page.getByRole('dialog', { name: /^Change the limit .*\?$/ }).getByRole('button', { name: 'Save limit' }).click();
    await expect(row).toContainText('$7.50');
    await page.screenshot({ path: path.join(SHOTS, 'budgets-scoped-1280.jpg'), fullPage: true, type: 'jpeg', quality: 70 });
    // A refusal is in the server's words: the limit is removed elsewhere while the dialog is open.
    await row.getByRole('button', { name: /^Remove agent e2e-reviewer/ }).click();
    const remove = page.getByRole('dialog');
    await expect(remove).toContainText('Remove the limit agent e2e-reviewer, per ISO week (UTC)?');
    ax('run', 'budget', '--scope', 'agent', '--target', 'e2e-reviewer', '--period', 'week', '--remove');
    await remove.getByRole('button', { name: 'Remove limit' }).click();
    await expect(page.getByRole('alert').filter({ hasText: 'no agent limit per week is set for e2e-reviewer' })).toBeVisible();
    await expect(limits.getByRole('row').filter({ hasText: 'agent e2e-reviewer' })).toHaveCount(0);
    // Add it again and remove it from the page.
    ax('run', 'budget', '--scope', 'agent', '--target', 'e2e-reviewer', '--period', 'week', '--max-runs', '3');
    await page.reload();
    const again = card.getByRole('table', { name: 'Limits' }).getByRole('row').filter({ hasText: 'agent e2e-reviewer' });
    await again.getByRole('button', { name: /^Remove agent e2e-reviewer/ }).click();
    await page.getByRole('dialog').getByRole('button', { name: 'Remove limit' }).click();
    await expect(card.getByRole('table', { name: 'Limits' }).getByRole('row').filter({ hasText: 'agent e2e-reviewer' })).toHaveCount(0);
    expect(budgetTargets()).not.toContain('e2e-reviewer');
    // A failed read is an error with the server's text, never an empty page.
    await page.route(TOOL, async (route) => {
      if (actionOf(route) === 'limits') await route.fulfill({ json: { text: 'the budget settings could not be read', isError: true, structuredContent: null } });
      else await route.continue();
    });
    await page.reload();
    await expect(page.getByRole('main').getByRole('alert').filter({ hasText: 'the budget settings could not be read' }).first()).toBeVisible();
    await expect(page.getByRole('main').locator('[data-field="budget-limits"]')).toHaveCount(0);
  } finally {
    try { ax('run', 'budget', '--scope', 'agent', '--clear'); } catch { /* nothing left to clear */ }
  }
});

// SPEC-11 U6: the Runs page filters on the server, with a cursor for older runs. A run that is not among
// the newest hundred is found by its state and date; the detail names the revision, trigger, blocking
// reason and snapshot; Replay starts a replay; a failed read is an error, never "No runs".
test('11-D: a run outside the newest hundred is found by state and date; its detail has the revision, trigger and reason; Replay starts a replay', async ({ page }) => {
  test.setTimeout(120_000);
  const db = openAxDb(ALPHA_DIR);
  const DAY = 86_400_000;
  const target = db.prepare("SELECT id, created_at AS created FROM orch_runs WHERE agent_id = 'e2e-writer' AND state = 'completed' AND snapshot_hash IS NOT NULL ORDER BY created_at LIMIT 1").get() as { id: string; created: number };
  const old = Date.now() - 40 * DAY;
  const day = new Date(old).toISOString().slice(0, 10);
  const frame = page.locator('.page-frame:not([hidden])');
  try {
    // 110 newer runs push the seeded run out of the newest hundred; their ids sort first (a-11d-…).
    const insert = db.prepare("INSERT INTO orch_runs (id, agent_id, agent_version, vendor, state, trigger_kind, created_at) VALUES (?, 'e2e-writer', 1, 'claude', 'completed', 'manual', ?)");
    for (let n = 0; n < 110; n += 1) insert.run(`a-11d-${String(n).padStart(3, '0')}`, Date.now() - 2 * DAY - n * 1_000);
    db.prepare('UPDATE orch_runs SET created_at = ? WHERE id = ?').run(old, target.id);
    await connect(page);
    await page.goto('/#/agents/runs');
    const table = page.getByRole('table', { name: 'Runs' });
    await expect(table).toBeVisible();
    // One virtual list: the server counts every run at once, and only the rows in view are drawn.
    // The end of the list is read when it is scrolled to, at its offset, not filtered in the browser.
    const scroller = page.getByRole('main').locator('.orch-scroll.vlist').first();
    await expect.poll(async () => Number(await scroller.getAttribute('data-total'))).toBeGreaterThan(110);
    expect(await table.getByRole('row').count()).toBeLessThan(60);
    await scroller.evaluate((el) => { el.scrollTop = el.scrollHeight; });
    const last = Number(await scroller.getAttribute('data-total')) + 1;
    await expect(table.locator(`tr[aria-rowindex="${last}"]:not(.data-table-placeholder)`)).toBeVisible({ timeout: 10_000 });
    await expect(page.getByRole('main').getByTestId('scroll-end')).toHaveCount(0);
    const filters = page.getByRole('form', { name: 'Run filters' });
    // A From after the To is said and cannot be applied.
    await filters.getByLabel('From (UTC date)').fill('2026-02-02');
    await filters.getByLabel('To (UTC date)').fill('2026-02-01');
    await expect(filters.getByRole('alert')).toContainText('The From date is after the To date.');
    await expect(filters.getByRole('button', { name: 'Apply filters' })).toBeDisabled();
    // State and date: the server finds the run of 40 days ago.
    await filters.getByRole('combobox', { name: 'State' }).selectOption('completed');
    await filters.getByLabel('From (UTC date)').fill(day);
    await filters.getByLabel('To (UTC date)').fill(day);
    await filters.getByRole('button', { name: 'Apply filters' }).click();
    await expect(table.getByRole('row')).toHaveCount(2);
    await expect(page.getByRole('main').getByTestId('scroll-end')).toHaveCount(0);
    // The CLI finds the same run with the same filters.
    const cli = JSON.parse(ax('run', 'list', '--state', 'completed', '--from', day, '--to', day, '--json')) as { id: string }[];
    expect(cli.map((run) => run.id)).toEqual([target.id]);
    await noSidewaysScroll(page, 'runs 11-D filtered');
    await axeClean(page, 'runs 11-D filtered');
    // The detail: revision, runtime, trigger, cost with its kind, no blocking reason, the snapshot.
    await table.getByRole('row').nth(1).getByRole('button', { name: /^Open run/ }).click();
    const drawer = page.getByRole('dialog');
    const facts = drawer.getByRole('definition');
    await expect(facts.first()).toBeVisible();
    await expect(drawer.locator('[data-field="run.agentVersion"]')).toContainText(/v\d+/);
    await expect(drawer.locator('[data-field="run.vendor"]')).toContainText('claude');
    await expect(drawer.locator('[data-field="run.trigger"]')).toContainText('manual');
    await expect(drawer.locator('[data-field="run.cost"]')).toBeVisible();
    await expect(drawer.locator('[data-field="blockingReason"]')).toContainText('none');
    await expect(drawer.locator('[data-field="snapshot"]')).not.toContainText('none');
    await expect(drawer.getByLabel('Output')).toContainText('e2e stand-in runtime: line one');
    await axeClean(page, 'run detail 11-D');
    await page.screenshot({ path: path.join(SHOTS, 'run-detail-11d-1280.jpg'), type: 'jpeg', quality: 70 });
    // Replay asks first, then starts a replay of this run.
    await drawer.getByRole('button', { name: /^Replay/ }).click();
    const ask = page.getByRole('dialog', { name: /^Replay run/ });
    await expect(ask).toContainText('without push or deployment permission');
    await ask.getByRole('button', { name: 'Replay', exact: true }).click();
    await expect.poll(() => Number((db.prepare('SELECT count(*) AS n FROM orch_runs WHERE replay_of = ?').get(target.id) as { n: number }).n)).toBe(1);
    expect(Number((db.prepare("SELECT count(*) AS n FROM orch_audit WHERE action = 'run.replay' AND subject = ?").get(target.id) as { n: number }).n)).toBe(1);
    await page.keyboard.press('Escape');
    // The blocked reviewer run names why it is blocked.
    await filters.getByRole('button', { name: 'Clear filters' }).click();
    // Clear empties the form at once: a field typed in right after it starts from nothing.
    await expect(filters.getByRole('combobox', { name: 'State' })).toHaveValue('');
    await filters.getByLabel('Agent', { exact: true }).fill('e2e-reviewer');
    await filters.getByRole('button', { name: 'Apply filters' }).click();
    await expect(table.getByRole('row').filter({ hasText: 'e2e-reviewer' }).first()).toBeVisible();
    await expect(table.getByRole('row').filter({ hasText: 'e2e-writer' })).toHaveCount(0);
    await table.getByRole('row').filter({ hasText: 'e2e-reviewer' }).first().getByRole('button', { name: /^Open run/ }).click();
    await expect(page.getByRole('dialog').locator('[data-field="blockingReason"]')).not.toContainText('none');
    await page.keyboard.press('Escape');
    // A failed read is an error with the server's text, never "No runs".
    await page.route(TOOL, async (route) => {
      if (actionOf(route) === 'runs') await route.fulfill({ json: { text: 'the runs could not be read here', isError: true, structuredContent: null } });
      else await route.continue();
    });
    await page.reload();
    await expect(page.getByRole('main').getByRole('alert').filter({ hasText: 'the runs could not be read here' }).first()).toBeVisible();
    await expect(frame.getByText(/^No runs/)).toHaveCount(0);
  } finally {
    db.prepare("DELETE FROM orch_runs WHERE id LIKE 'a-11d-%'").run();
    db.prepare('UPDATE orch_runs SET created_at = ? WHERE id = ?').run(target.created, target.id);
    for (const row of db.prepare('SELECT id FROM orch_runs WHERE replay_of = ?').all(target.id) as { id: string }[]) {
      try { ax('run', 'cancel', row.id); } catch { /* it has finished */ }
    }
    db.close();
  }
});

// Fix batch RD-3 (review 12): the Definition tab showed "No text." when the agent's text could not be read,
// as if the agent had an empty prompt (N15). A refusal shows the server's words and Try again; so does a call
// that got no answer; the no-grant source view says why it shows only the text, and the error when that fails.
test('fix batch RD-3: a failed read of the agent text shows the error and Try again, never No text.', async ({ page }) => {
  const AGENTS = /\/remote\/tools\/ax_agents$/;
  let mode: 'refuse' | 'drop' = 'refuse';
  await page.route(AGENTS, async (route) => {
    const args = (route.request().postDataJSON() as { arguments?: { name?: unknown } } | null)?.arguments ?? {};
    if (args.name !== 'e2e-writer') return route.continue();
    if (mode === 'drop') return route.abort('connectionreset');
    return route.fulfill({ json: { text: 'agent store locked', structuredContent: null, isError: true } });
  });
  await connect(page);
  await page.goto('/#/shared/agents/e2e-writer');
  const card = page.locator('.page-frame:not([hidden]) .detail-card');
  const refused = card.getByRole('alert').filter({ hasText: 'agent store locked' });
  await expect(refused).toContainText('The text of e2e-writer could not be read');
  await expect(card.getByText('No text.')).toHaveCount(0);
  await expect(refused.getByRole('button', { name: 'Try again' })).toBeVisible();

  // No answer at all: said as one, never an empty definition.
  mode = 'drop';
  await refused.getByRole('button', { name: 'Try again' }).click();
  await expect(card.getByRole('alert').filter({ hasText: 'could not be reached' })).toBeVisible();
  await expect(card.getByText('No text.')).toHaveCount(0);
});

// Last: it stops the remote server.
// SPEC-11 U5, scenario 9: the Overview's Health card shows the health model the server reads, the same
// one `ax worker health --json` prints for this project.
test('11-C: the Overview shows the health model: service lease, heartbeats, schema, busy errors, WAL and queue, as ax worker health reads them', async ({ page }) => {
  const cli = JSON.parse(ax('worker', 'health', '--json')) as {
    service: { state: string; owner?: string | null };
    database: { schemaVersion: number; expectedVersion: number } | null;
  };
  await connect(page);
  await page.goto('/#/agents/overview');
  const card = page.getByTestId('orch-health');
  await expect(card).toBeVisible();
  await expect(card.locator('[data-field="health.ready"]')).toBeVisible();
  const service = card.locator('[data-field="health.service"]');
  if (cli.service.state === 'running' && cli.service.owner) await expect(service).toContainText(`running in ${cli.service.owner}`);
  else await expect(service).toBeVisible();
  const schema = cli.database ? `step ${cli.database.schemaVersion} of ${cli.database.expectedVersion}` : 'step';
  await expect(card.locator('[data-field="health.database.schemaVersion"]')).toContainText(schema);
  await expect(card.locator('[data-field="health.database.busyErrors"]')).toContainText(/\d+ since the server started/);
  await expect(card.locator('[data-field="health.database.walBytes"]')).toContainText(/B|no WAL file/);
  await expect(card.locator('[data-field="health.database.incident"]')).toContainText('none recorded');
  await expect(card.locator('[data-field="health.runs.queueDepth"]')).toContainText(/\d+ \(\d+ queued, \d+ retrying, \d+ pending\)/);
  // The Runs card says which figures count every run.
  await expect(page.getByText('running, queued, waiting and blocked count every run')).toBeVisible();
  for (const width of [390, 1280]) {
    await page.setViewportSize({ width, height: 900 });
    await noSidewaysScroll(page, `overview health at ${width}`);
  }
  await axeClean(page, 'overview health');
  await page.screenshot({ path: path.join(SHOTS, 'overview-health-1280.jpg'), fullPage: true, type: 'jpeg', quality: 70 });
});

// Admin polish: one run started on the agent page is followed through every orchestration page that
// records it: the Runs list and its drawer (state badge, facts, timeline), the Events list and the audit trail.
test('polish: a run started on the agent page shows in Runs, its drawer, Events and the audit trail', async ({ page }) => {
  await connect(page);
  await page.goto('/#/shared/agents/e2e-writer');
  await page.getByRole('radiogroup', { name: 'Agent' }).getByRole('radio', { name: 'Run' }).click();
  await page.getByRole('button', { name: 'Run e2e-writer' }).click();
  const dialog = page.getByRole('dialog', { name: 'Run e2e-writer' });
  await dialog.getByRole('textbox', { name: 'Prompt' }).fill('polish e2e run');
  const run = dialog.getByRole('button', { name: 'Run', exact: true });
  const although = dialog.getByRole('checkbox', { name: /^Run although/ });
  if (await although.count()) await although.check();
  await expect(run).toBeEnabled({ timeout: 15_000 });
  const started = page.waitForResponse((response) => TOOL.test(response.url())
    && (response.request().postDataJSON() as { arguments?: { action?: unknown } }).arguments?.action === 'runStart');
  await run.click();
  const id = /[0-9a-f]{32}/.exec(await (await started).text())?.[0] ?? '';
  expect(id).not.toBe('');
  const short = id.slice(0, 8);
  await expect(dialog.getByRole('region', { name: 'The started run' })).toBeVisible({ timeout: 10_000 });
  await dialog.getByRole('button', { name: 'Done' }).click();

  // Runs: the row, then its drawer with the state, the facts and the timeline of state changes.
  await page.goto('/#/agents/runs');
  const row = page.getByRole('table', { name: 'Runs' }).getByRole('row').filter({ has: page.getByRole('button', { name: new RegExp(`^Open run ${short}`) }) });
  await expect(row).toBeVisible({ timeout: 20_000 });
  await expect(row).toContainText(/completed|failed|running|queued|preparing/);
  await row.getByRole('button', { name: new RegExp(`^Open run ${short}`) }).click();
  const drawer = page.getByRole('dialog', { name: new RegExp(`^run ${short}`) });
  await expect(drawer.locator('[data-field="run.state"]')).toBeVisible();
  await expect(drawer.getByRole('list', { name: 'State changes' }).getByRole('listitem').first()).toContainText('pending');
  await noSidewaysScroll(page, 'polish run drawer');
  await page.keyboard.press('Escape');

  // Events: the run's own event names it as the cause once it finished.
  await page.goto('/#/agents/events');
  await expect(page.getByRole('table', { name: 'Events' }).getByRole('row').filter({ hasText: short }).first()).toBeVisible({ timeout: 30_000 });

  // Audit trail: the start is recorded with the run's id.
  await page.goto('/#/agents/audit');
  const start = page.getByRole('table', { name: 'Audit trail' }).getByRole('row').filter({ hasText: id });
  await expect(start.first()).toContainText('run.start');
  await axeClean(page, 'polish audit trail');
});

test('with the server stopped a page says the environment cannot be reached, naming the connection', async ({ page }) => {
  await connect(page);
  await page.goto('/#/agents/runs');
  await expect(page.getByRole('table', { name: 'Runs' })).toBeVisible();
  const config = env('AX_E2E_REMOTE_CONFIG');
  execFileSync('pkill', ['-f', `mcp remote serve --config ${config}`]);
  // The page's next read fails: the Runs list keeps its last read and says why (fix 10-A2), never an empty list.
  const kept = page.getByRole('main').locator('[data-field="stale-read"]').filter({ hasText: 'The runs could not be read again' });
  await expect(kept).toBeVisible({ timeout: 30_000 });
  await expect(kept).toHaveAttribute('role', 'alert');
  await expect(page.getByRole('table', { name: 'Runs' })).toBeVisible();
  await expect(page.getByRole('main').getByText('No runs yet', { exact: true })).toHaveCount(0);
  // A page read for the first time says the environment cannot be reached, with the connection's name.
  await page.evaluate(() => { location.hash = '#/agents/audit'; });
  const view = page.getByRole('main').getByRole('alert').filter({ hasText: `${NAME} could not be reached for the audit trail` });
  await expect(view).toBeVisible({ timeout: 30_000 });
  await expect(page.getByRole('main').getByText('Nothing recorded yet', { exact: true })).toHaveCount(0);
  await page.screenshot({ path: path.join(SHOTS, 'unavailable-runs-1280.jpg'), type: 'jpeg', quality: 70 });
  // A fresh load cannot connect at all: the shell says which environment is unavailable.
  await page.reload();
  const shell = page.getByRole('alert').filter({ hasText: `${NAME} is unavailable.` });
  await expect(shell).toBeVisible({ timeout: 20_000 });
  await expect(shell).toContainText('could not be reached');
  await expect(page.getByRole('button', { name: 'Try again' })).toBeVisible();
  await page.screenshot({ path: path.join(SHOTS, 'unavailable-1280.jpg'), type: 'jpeg', quality: 70 });
});
