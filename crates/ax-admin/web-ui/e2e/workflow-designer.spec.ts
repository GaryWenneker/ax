import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Locator, type Page } from '@playwright/test';

// The workflow designer (docs/specs/agent-orchestration-overhaul/SPEC-10.md U1, U2, U4; scenario 1).
// It needs the seeded harness (the agents e2e-writer and e2e-reviewer, and the workflow e2e-release):
//   AX_E2E_SEED_ORCHESTRATION=1 AX_E2E_PLAYWRIGHT_ARGS="e2e/workflow-designer.spec.ts" tools/ax-admin-e2e.sh AX AX_ADMIN
// Screenshots go to docs/specs/agent-orchestration-overhaul/evidence/10/.
test.skip(process.env.AX_E2E_SEEDED !== '1', 'needs AX_E2E_SEED_ORCHESTRATION=1 (the seeded harness)');
test.describe.configure({ mode: 'serial' });
test.use({ actionTimeout: 10_000 });

const env = (name: string): string => process.env[name] ?? '';
const ALPHA = env('AX_E2E_ALPHA_URL');
const ALPHA_DIR = env('AX_E2E_ALPHA_DIR');
const ADMIN_KEY = env('AX_E2E_ADMIN_KEY');
const AX = env('AX_E2E_AX_BIN');
const NAME = 'Alpha designer';
const SHOTS = path.resolve(process.cwd(), '../../../docs/specs/agent-orchestration-overhaul/evidence/10');

const ax = (...args: string[]) => execFileSync(AX, args, { cwd: ALPHA_DIR, stdio: 'pipe' }).toString();

test.beforeAll(() => {
  fs.mkdirSync(SHOTS, { recursive: true });
});

test.beforeEach(async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.addInitScript(() => window.localStorage.setItem('ax-admin:mode', 'hardcore'));
});

async function connect(page: Page) {
  await page.goto('/');
  const fresh = page.getByTestId('connect-screen');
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

async function axeClean(page: Page, label: string) {
  const result = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa']).analyze();
  const found = result.violations.map((violation) => `${violation.id} (${violation.impact}): ${violation.nodes.slice(0, 3).map((node) => node.target.join(' ')).join(' | ')}`);
  expect(found, `${label}: axe`).toEqual([]);
}

async function noSidewaysScroll(page: Page, label: string) {
  const { scroll, client } = await page.evaluate(() => ({ scroll: document.documentElement.scrollWidth, client: document.documentElement.clientWidth }));
  expect(scroll, `${label}: the page is ${scroll}px wide in a ${client}px viewport`).toBeLessThanOrEqual(client);
}

const canvas = (page: Page) => page.getByRole('group', { name: 'Workflow canvas' });
const nodeOn = (page: Page, id: string) => page.locator(`[data-node-id="${id}"]`);
const panel = (page: Page) => page.locator('.wf-panel');
const status = (page: Page) => page.locator('.wf-status');
const source = (page: Page) => page.getByRole('textbox', { name: 'Source' });
const definition = async (page: Page): Promise<{ id: string; nodes: { id: string; needs?: string[]; when?: unknown; secs?: number; timeoutSecs?: number; agent?: string }[]; layout?: Record<string, { x: number; y: number }> }> => JSON.parse(await source(page).inputValue());

async function centre(locator: Locator): Promise<{ x: number; y: number }> {
  const box = await locator.boundingBox();
  if (!box) throw new Error('not on screen');
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

/** Drags with the mouse from one point to another in small steps. */
async function dragBetween(page: Page, from: { x: number; y: number }, to: { x: number; y: number }) {
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(from.x + (to.x - from.x) / 3, from.y + (to.y - from.y) / 3, { steps: 4 });
  await page.mouse.move(to.x, to.y, { steps: 6 });
  await page.mouse.up();
}

test('10-01 scenario 1: add, connect, move, auto-layout, delete an edge, configure, save, and reopen the same graph', async ({ page }) => {
  test.setTimeout(180_000);
  try { ax('workflow', 'delete', 'e2e-designed'); } catch { /* not there yet */ }
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  await page.goto('/#/agents/workflows');
  await page.getByRole('button', { name: 'New workflow' }).click();
  await expect(canvas(page)).toBeVisible();

  // The workflow itself: nothing selected shows its id and name.
  await panel(page).getByRole('textbox', { name: 'Workflow id' }).fill('e2e-designed');
  await panel(page).getByRole('textbox', { name: 'Name' }).fill('E2E designed');

  // Three nodes from the palette: two by their buttons, one by its key.
  const tools = page.getByRole('toolbar', { name: 'Designer tools' });
  await tools.getByRole('button', { name: /^Agent/ }).click();
  await expect(status(page)).toHaveText('Added agent node agent-1.');
  await panel(page).getByRole('textbox', { name: 'Agent', exact: true }).fill('e2e-writer');
  await panel(page).getByRole('textbox', { name: 'Prompt' }).fill('Write the notes for {{input}}');
  await tools.getByRole('button', { name: /^Approval/ }).click();
  await nodeOn(page, 'approval-1').focus();
  await page.keyboard.press('w');
  await expect(status(page)).toHaveText('Added wait node wait-1.');
  for (const id of ['agent-1', 'approval-1', 'wait-1']) await expect(nodeOn(page, id)).toBeVisible();

  // Connect by dragging from agent-1's port onto approval-1.
  await dragBetween(page, await centre(page.locator('[data-port="agent-1"]')), await centre(nodeOn(page, 'approval-1').locator('.wf-node-box')));
  await expect(status(page)).toHaveText('Connected: approval-1 needs agent-1.');
  // Connect by keyboard: select approval-1, C, then Enter on wait-1.
  await nodeOn(page, 'approval-1').focus();
  await page.keyboard.press('Enter');
  await page.keyboard.press('c');
  await expect(status(page)).toContainText('Connect mode');
  await nodeOn(page, 'wait-1').focus();
  await page.keyboard.press('Enter');
  await expect(status(page)).toHaveText('Connected: wait-1 needs approval-1.');
  // A cycle is refused with a message, and nothing changes.
  await dragBetween(page, await centre(page.locator('[data-port="wait-1"]')), await centre(nodeOn(page, 'agent-1').locator('.wf-node-box')));
  await expect(status(page)).toContainText('would make a cycle');
  expect((await definition(page)).nodes.find((n) => n.id === 'agent-1')?.needs).toBeUndefined();

  // Move one: its stored position follows the mouse.
  const before = (await definition(page)).layout?.['wait-1'];
  expect(before).toBeTruthy();
  const waitBox = await centre(nodeOn(page, 'wait-1').locator('.wf-node-box'));
  await dragBetween(page, waitBox, { x: waitBox.x + 60, y: waitBox.y + 80 });
  await expect(status(page)).toContainText('Moved wait-1');
  const after = (await definition(page)).layout?.['wait-1'];
  expect(after!.y).toBeGreaterThan(before!.y);

  // Auto-layout puts them left to right in the order they need each other.
  await tools.getByRole('button', { name: /^Auto-layout/ }).click();
  await expect(status(page)).toContainText('Laid out automatically');
  const laid = (await definition(page)).layout!;
  expect(laid['agent-1']!.x).toBeLessThan(laid['approval-1']!.x);
  expect(laid['approval-1']!.x).toBeLessThan(laid['wait-1']!.x);

  // An extra need from the panel, then that edge is selected on the canvas and deleted with the key.
  await nodeOn(page, 'wait-1').click();
  await panel(page).getByRole('combobox', { name: 'Add a need' }).selectOption('agent-1');
  await panel(page).getByRole('button', { name: 'Add need' }).click();
  await expect(status(page)).toHaveText('Connected: wait-1 needs agent-1.');
  const extra = canvas(page).getByRole('button', { name: 'Connection from agent-1 to wait-1' });
  await extra.locator('.wf-edge-handle').click();
  await expect(extra).toHaveAttribute('aria-pressed', 'true');
  await page.keyboard.press('Delete');
  await expect(status(page)).toHaveText('Removed the connection from agent-1 to wait-1.');
  await expect(extra).toHaveCount(0);
  expect((await definition(page)).nodes.find((n) => n.id === 'wait-1')?.needs).toEqual(['approval-1']);

  // Configure in the panel: the wait, the approval timeout, and a guard drawn on its edge with a text label.
  await nodeOn(page, 'wait-1').click();
  await panel(page).getByRole('textbox', { name: 'Wait (seconds)' }).fill('120');
  await nodeOn(page, 'approval-1').click();
  await panel(page).getByRole('textbox', { name: 'Timeout (seconds)' }).fill('3600');
  await canvas(page).getByRole('button', { name: 'Connection from agent-1 to approval-1' }).locator('.wf-edge-handle').click();
  await panel(page).getByRole('combobox', { name: 'Run only when' }).selectOption('outcome');
  await expect(canvas(page).locator('.wf-edge-label')).toHaveText('if agent-1 completed');
  // Laid out again, the gap before approval-1 is wide enough for the guard's words.
  await nodeOn(page, 'agent-1').focus();
  await page.keyboard.press('l');
  await expect(status(page)).toContainText('Laid out automatically');
  const spaced = (await definition(page)).layout!;
  expect(spaced['approval-1']!.x - spaced['agent-1']!.x).toBeGreaterThan(laid['approval-1']!.x - laid['agent-1']!.x);
  // The dependency view: approval-1 selected shows agent-1 as its ancestor and wait-1 as its dependant, in words.
  await nodeOn(page, 'approval-1').click();
  await expect(nodeOn(page, 'agent-1').locator('.wf-node-tags')).toHaveText('ancestor');
  await expect(nodeOn(page, 'wait-1').locator('.wf-node-tags')).toHaveText('dependant');
  // The list view says the same graph.
  const list = page.getByRole('region', { name: 'Graph as a list' });
  await expect(list.getByRole('button', { name: 'Connection from agent-1 to approval-1, guarded: if agent-1 completed' })).toBeVisible();

  // The YAML view of the same form, parsed back.
  const radios = page.getByRole('radiogroup', { name: 'Source format' });
  await radios.getByRole('radio', { name: 'YAML' }).click();
  await expect(source(page)).toHaveValue(/^id: e2e-designed\n/);
  await radios.getByRole('radio', { name: 'JSON' }).click();
  const designed = await definition(page);
  expect(designed.nodes.map((n) => n.id)).toEqual(['agent-1', 'approval-1', 'wait-1']);
  expect(designed.nodes.find((n) => n.id === 'approval-1')?.when).toEqual({ node: 'agent-1', outcome: 'completed' });

  await page.getByRole('button', { name: 'Check', exact: true }).click();
  await expect(page.getByRole('status').filter({ hasText: /^Valid\./ })).toBeVisible({ timeout: 15_000 });
  await canvas(page).scrollIntoViewIfNeeded();
  await expect(canvas(page).locator('.wf-node-box').first()).toBeVisible();
  await page.screenshot({ path: path.join(SHOTS, 'designer-1280.jpg'), fullPage: true, type: 'jpeg', quality: 70 });
  const saved = await source(page).inputValue();
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText('The workflow was stored as a new version.')).toBeVisible();
  await expect(canvas(page)).toHaveCount(0);
  expect(ax('workflow', 'show', 'e2e-designed')).toContain('e2e-designed');

  // Reopen: the same graph and the same positions.
  await page.getByRole('button', { name: 'Edit e2e-designed' }).click();
  await expect(canvas(page)).toBeVisible();
  await expect(source(page)).toHaveValue(saved);
  for (const id of ['agent-1', 'approval-1', 'wait-1']) await expect(nodeOn(page, id)).toBeVisible();
  await expect(canvas(page).locator('.wf-edge-label')).toHaveText('if agent-1 completed');
});

test('10-04: problems of Check and of a refused save are shown on their node and in a list', async ({ page }) => {
  test.setTimeout(120_000);
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  await page.goto('/#/agents/workflows');
  await page.getByRole('button', { name: 'New workflow' }).click();
  await panel(page).getByRole('textbox', { name: 'Workflow id' }).fill('e2e-problems');
  const tools = page.getByRole('toolbar', { name: 'Designer tools' });
  await tools.getByRole('button', { name: /^Agent/ }).click();
  await panel(page).getByRole('textbox', { name: 'Agent', exact: true }).fill('e2e-ghost-agent');
  await tools.getByRole('button', { name: /^Wait/ }).click();
  await page.getByRole('button', { name: 'Check', exact: true }).click();
  await expect(page.getByRole('status').filter({ hasText: /^Not valid/ })).toBeVisible({ timeout: 15_000 });
  const problems = page.getByRole('region', { name: /problems? at the last check/ });
  await expect(problems).toBeVisible();
  await expect(problems.getByRole('button', { name: /node agent-1/ }).first()).toBeVisible();
  await expect(nodeOn(page, 'agent-1').locator('.wf-node-tags')).toContainText('problem');
  await expect(nodeOn(page, 'wait-1').locator('.wf-node-tags')).toContainText('problem');
  // A problem selects its node.
  await problems.getByRole('button', { name: /node wait-1/ }).first().click();
  await expect(nodeOn(page, 'wait-1')).toHaveAttribute('aria-pressed', 'true');
  await axeClean(page, 'designer with problems');

  // A save is refused for the same reasons: said beside the form, and the problems stay on the canvas.
  await page.getByRole('button', { name: 'Check', exact: true }).focus();
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByRole('alert').filter({ hasText: 'The workflow was not saved' })).toBeVisible({ timeout: 15_000 });
  await expect(nodeOn(page, 'agent-1').locator('.wf-node-tags')).toContainText('problem');
  await canvas(page).scrollIntoViewIfNeeded();
  await expect(canvas(page).locator('.wf-node-box').first()).toBeVisible();
  await page.screenshot({ path: path.join(SHOTS, 'designer-problems-1280.jpg'), fullPage: true, type: 'jpeg', quality: 70 });
});

const WIDTHS = [
  { width: 390, height: 844 },
  { width: 768, height: 1024 },
  { width: 1280, height: 900 },
] as const;

for (const theme of ['dark', 'light'] as const) {
  for (const size of WIDTHS) {
    test(`10-01: the designer at ${size.width} px in the ${theme} theme: axe clean, no sideways scroll`, async ({ page }) => {
      test.setTimeout(120_000);
      await page.addInitScript((value) => window.localStorage.setItem('ax-admin:theme', value), theme);
      await page.setViewportSize(size);
      await connect(page);
      await page.goto('/#/agents/workflows');
      await page.getByRole('button', { name: 'Edit e2e-release' }).click();
      await expect(nodeOn(page, 'write')).toBeVisible();
      await nodeOn(page, 'sign-off').click();
      await expect(panel(page).getByRole('heading', { name: /Node sign-off/ })).toBeVisible();
      await expect(nodeOn(page, 'write').locator('.wf-node-tags')).toHaveText('ancestor');
      await noSidewaysScroll(page, `designer at ${size.width} ${theme}`);
      await axeClean(page, `designer at ${size.width} ${theme}`);
      await canvas(page).scrollIntoViewIfNeeded();
      await expect(canvas(page).locator('.wf-node-box').first()).toBeVisible();
      await page.screenshot({ path: path.join(SHOTS, `designer-${theme}-${size.width}.jpg`), fullPage: true, type: 'jpeg', quality: 70 });
    });
  }
}
