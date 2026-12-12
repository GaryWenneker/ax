import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import { openAxDb } from './axDb';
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
  if (await page.getByTestId('active-name').filter({ hasText: new RegExp(`^${NAME}$`) }).count()) return;
  if (!(await fresh.isVisible())) {
    await page.getByRole('button', { name: 'Connections', exact: true }).click();
    await page.getByRole('dialog', { name: 'Connections' }).getByRole('button', { name: 'Add connection' }).click();
  }
  await page.getByLabel('Address').fill(ALPHA);
  await page.getByRole('textbox', { name: 'API key' }).fill(ADMIN_KEY);
  await page.getByLabel(/^Name/).fill(NAME);
  await page.getByRole('button', { name: (await fresh.isVisible()) ? 'Connect' : 'Save and connect', exact: true }).click();
  // Escape closes the Connections list only once the save has landed: pressed while "Save and connect" still
  // checks the address, it closed the form and the header was read before the save switched the environment
  // (the flake "08 scenario 12", fix batch 11). The header names the connection once the save is done.
  await expect(page.getByTestId('active-name')).toHaveText(NAME, { timeout: 20_000 });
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

/** The lowest contrast of any text in a pressed list item, from the colours drawn once its background
 * is (a transition may still run), or null while the background is not drawn yet (10-R17, 10-R18). */
async function pressedItemContrast(page: Page): Promise<number | null> {
  return page.locator('.wf-list-item[aria-pressed="true"]').first().evaluate((item) => {
    // Any CSS colour, as the browser draws it: a pixel painted with it on a canvas.
    const ctx = document.createElement('canvas').getContext('2d')!;
    const rgba = (css: string): number[] => {
      ctx.clearRect(0, 0, 1, 1);
      ctx.fillStyle = css;
      ctx.fillRect(0, 0, 1, 1);
      return [...ctx.getImageData(0, 0, 1, 1).data];
    };
    const lum = (c: number[]) => {
      const [r = 0, g = 0, b = 0] = c.slice(0, 3).map((v) => { const x = v / 255; return x <= 0.03928 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4; });
      return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    };
    const bg = rgba(getComputedStyle(item).backgroundColor);
    if (bg[3] !== 255) return null;
    const texts = [item, ...item.querySelectorAll('*')].filter((el) => [...el.childNodes].some((n) => n.nodeType === Node.TEXT_NODE && n.textContent?.trim()));
    return Math.min(...texts.map((el) => {
      const fg = lum(rgba(getComputedStyle(el).color));
      return (Math.max(fg, lum(bg)) + 0.05) / (Math.min(fg, lum(bg)) + 0.05);
    }));
  });
}

async function noSidewaysScroll(page: Page, label: string) {
  const { scroll, client } = await page.evaluate(() => ({ scroll: document.documentElement.scrollWidth, client: document.documentElement.clientWidth }));
  expect(scroll, `${label}: the page is ${scroll}px wide in a ${client}px viewport`).toBeLessThanOrEqual(client);
}

/** Opens a workflow by its address, as a link from a run or a schedule does: the way to ask for another
 *  workflow while the designer blade covers the list. */
const openByAddress = (page: Page, id: string) => page.evaluate((target) => { window.location.hash = `#/agents/workflows/${encodeURIComponent(`workflow:${target}`)}`; }, id);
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
  await expect(list.getByRole('button', { name: 'needs agent-1 (guarded: if agent-1 completed): connection from agent-1 to approval-1' })).toBeVisible();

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

// Review round 1 of SPEC-10: guards made in the panel, drafts per node, and stored keys ax does not know.
type When = { node: string; outcome?: string; field?: string; op?: string; value?: unknown };
const whenOf = async (page: Page, id: string): Promise<When | undefined> => (await definition(page)).nodes.find((n) => n.id === id)?.when as When | undefined;
const GUARDED = {
  id: 'e2e-guards',
  name: 'E2E guards',
  nodes: [
    { id: 'score', kind: 'agent', agent: 'e2e-writer', prompt: 'Score {{input}}',
      output: { schema: { type: 'object', properties: { verdict: { type: 'string' }, points: { type: 'number' } }, required: ['verdict', 'points'] } } },
    { id: 'gate', kind: 'approval', needs: ['score'] },
  ],
};

async function newWorkflow(page: Page) {
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  await page.goto('/#/agents/workflows');
  await page.getByRole('button', { name: 'New workflow' }).click();
  await expect(canvas(page)).toBeVisible();
}

test('10-R1 findings 1 to 3: a field guard is made in the panel, its value is typed as text, and exists has no value', async ({ page }) => {
  test.setTimeout(120_000);
  await newWorkflow(page);
  await source(page).fill(JSON.stringify(GUARDED));
  await canvas(page).getByRole('button', { name: /^Connection from score to gate/ }).locator('.wf-edge-handle').click();
  const label = canvas(page).locator('.wf-edge-label');

  // Finding 1: choosing a field guard makes one, shown as an incomplete field guard, never as an outcome guard.
  const mode = panel(page).getByRole('combobox', { name: 'Run only when' });
  await mode.selectOption('field');
  await expect(mode).toHaveValue('field');
  expect(await whenOf(page, 'gate')).toEqual({ node: 'score', field: '', op: 'eq', value: '' });
  await expect(label).toHaveText('if score.(no field chosen) = ""');
  await expect(panel(page).getByRole('combobox', { name: 'Outcome' })).toHaveCount(0);
  await expect(panel(page).getByText('Declared by the output of score: verdict, points.')).toBeVisible();
  await panel(page).getByLabel('Field', { exact: true }).fill('verdict');
  await expect(label).toHaveText('if score.verdict = ""');

  // Finding 2: the value is typed key by key and stays as typed; text is text, JSON is JSON.
  const value = panel(page).getByRole('textbox', { name: 'Value' });
  await value.click();
  await value.pressSequentially('ok');
  await expect(value).toHaveValue('ok');
  expect(await whenOf(page, 'gate')).toEqual({ node: 'score', field: 'verdict', op: 'eq', value: 'ok' });
  await expect(label).toHaveText('if score.verdict = "ok"');
  await value.fill('"3"');
  await expect(value).toHaveValue('"3"');
  expect((await whenOf(page, 'gate'))?.value).toBe('3');
  await panel(page).getByRole('combobox', { name: 'Comparison' }).selectOption('in');
  await value.fill('');
  await value.pressSequentially('["ok","fine"]');
  await expect(value).toHaveValue('["ok","fine"]');
  expect(await whenOf(page, 'gate')).toEqual({ node: 'score', field: 'verdict', op: 'in', value: ['ok', 'fine'] });
  await expect(label).toHaveText('if score.verdict in ["ok","fine"]');
  // What the panel made, the server takes.
  await page.getByRole('button', { name: 'Check', exact: true }).click();
  await expect(page.getByRole('status').filter({ hasText: /^Valid\./ })).toBeVisible({ timeout: 15_000 });

  // Finding 3: a field without op or value is read as exists: the comparison says so and there is no value.
  const bare = { ...GUARDED, nodes: [GUARDED.nodes[0], { ...GUARDED.nodes[1], when: { node: 'score', field: 'verdict' } }] };
  await source(page).fill(JSON.stringify(bare));
  await expect(panel(page).getByRole('combobox', { name: 'Comparison' })).toHaveValue('exists');
  await expect(panel(page).getByRole('textbox', { name: 'Value' })).toHaveCount(0);
  await expect(label).toHaveText('if score.verdict exists');
});

test('10-R1 finding 4: a draft that does not read stays with its node and holds Save until it is fixed', async ({ page }) => {
  test.setTimeout(120_000);
  await newWorkflow(page);
  const tools = page.getByRole('toolbar', { name: 'Designer tools' });
  const save = page.getByRole('button', { name: 'Save', exact: true });
  await tools.getByRole('button', { name: /^Wait/ }).click();
  await tools.getByRole('button', { name: /^Wait/ }).click();
  await nodeOn(page, 'wait-1').click();
  const secs = panel(page).getByRole('textbox', { name: 'Wait (seconds)' });
  await secs.fill('abc');
  await expect(secs).toHaveAttribute('aria-invalid', 'true');
  await expect(save).toBeDisabled();
  await expect(page.getByText('Not saved yet: Wait (seconds) of wait-1 does not read (A whole number, 0 or more.). Fix or clear it to save.')).toBeVisible();
  // Another node with the same stored value shows its own value, not the text typed for wait-1.
  await nodeOn(page, 'wait-2').click();
  await expect(secs).toHaveValue('60');
  await expect(secs).toHaveAttribute('aria-invalid', 'false');
  await expect(save).toBeEnabled();
  await nodeOn(page, 'wait-1').click();
  await expect(secs).toHaveValue('60');
  await secs.fill('9x');
  await expect(save).toBeDisabled();
  await secs.fill('90');
  await expect(save).toBeEnabled();
  expect((await definition(page)).nodes.find((n) => n.id === 'wait-1')?.secs).toBe(90);

  // The output schema of an agent node: the same.
  await tools.getByRole('button', { name: /^Agent/ }).click();
  await tools.getByRole('button', { name: /^Agent/ }).click();
  await nodeOn(page, 'agent-1').click();
  const schema = panel(page).getByRole('textbox', { name: 'Output schema (JSON)' });
  await schema.fill('{"type": ');
  await expect(save).toBeDisabled();
  await nodeOn(page, 'agent-2').click();
  await expect(schema).toHaveValue('');
  await expect(save).toBeEnabled();
});

test('10-R1 finding 6: a stored workflow with keys ax does not know opens with them named, and Save asks before it leaves them out', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'e2e-unknown', name: 'E2E unknown', nodes: [{ id: 'pause', kind: 'wait', secs: 5 }] });
  const db = openAxDb(ALPHA_DIR);
  const body = () => String((db.prepare('SELECT body FROM orch_workflows WHERE id = ?').get('e2e-unknown') as { body: string }).body);
  const version = () => Number((db.prepare('SELECT version FROM orch_workflows WHERE id = ?').get('e2e-unknown') as { version: number }).version);
  try {
    // As an older or newer ax may have stored it: keys this ax does not know.
    db.prepare('UPDATE orch_workflows SET body = ? WHERE id = ?')
      .run(JSON.stringify({ id: 'e2e-unknown', name: 'E2E unknown', colour: 'teal', nodes: [{ id: 'pause', kind: 'wait', secs: 5, tint: 'red' }] }), 'e2e-unknown');
    const stored = version();
    await page.setViewportSize({ width: 1280, height: 1000 });
    await connect(page);
    await page.goto('/#/agents/workflows');
    await page.getByRole('button', { name: 'Edit e2e-unknown' }).click();
    await expect(canvas(page)).toBeVisible();
    const note = page.getByRole('region', { name: 'Keys ax does not know' });
    await expect(note).toContainText('unknown key: colour');
    await expect(note).toContainText('unknown key: nodes[0].tint');
    await expect(note).toContainText('Saving stores the workflow without them');
    await axeClean(page, 'designer with unknown keys');

    // Save asks first; keeping them stores nothing.
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    const ask = page.getByRole('dialog', { name: 'Save without the unknown keys?' });
    await expect(ask).toContainText('colour');
    await ask.getByRole('button', { name: 'Keep editing' }).click();
    await expect(ask).toHaveCount(0);
    expect(version()).toBe(stored);
    expect(body()).toContain('teal');

    // Saving without them, said so: the new version has none of them.
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await page.getByRole('dialog', { name: 'Save without the unknown keys?' }).getByRole('button', { name: 'Save without them' }).click();
    await expect(page.getByText('The workflow was stored as a new version.')).toBeVisible();
    expect(version()).toBe(stored + 1);
    expect(body()).not.toContain('teal');
    expect(body()).not.toContain('tint');
  } finally {
    db.close();
  }
});

// Review round 2 of SPEC-10: a reload after a conflict reads the keys ax does not know again, an unsaved
// canvas is not dropped without a question, and a node id that does not read holds Save.
const changeElsewhere = (body: Record<string, unknown>) => {
  const file = path.join(ALPHA_DIR, `${String(body.id)}.json`);
  fs.writeFileSync(file, JSON.stringify(body));
  ax('workflow', 'create', file);
};

test('10-R2 finding A1: Reload after a conflict reads the unknown keys of the stored version, and Save asks about those, not the old ones', async ({ page }) => {
  test.setTimeout(150_000);
  const id = 'e2e-reloaded';
  const plain = { id, name: 'E2E reloaded', nodes: [{ id: 'pause', kind: 'wait', secs: 5 }] };
  storeWorkflow(plain);
  const db = openAxDb(ALPHA_DIR);
  const body = () => String((db.prepare('SELECT body FROM orch_workflows WHERE id = ?').get(id) as { body: string }).body);
  const version = () => Number((db.prepare('SELECT version FROM orch_workflows WHERE id = ?').get(id) as { version: number }).version);
  const addColour = () => db.prepare('UPDATE orch_workflows SET body = ? WHERE id = ?').run(JSON.stringify({ ...JSON.parse(body()), colour: 'teal' }), id);
  const note = page.getByRole('region', { name: 'Keys ax does not know' });
  const save = page.getByRole('button', { name: 'Save', exact: true });
  const ask = page.getByRole('dialog', { name: 'Save without the unknown keys?' });
  const conflictThenReload = async (asked = false) => {
    await save.click();
    // Opened with unknown keys, Save asks about those first.
    if (asked) await ask.getByRole('button', { name: 'Save without them' }).click();
    await expect(page.getByText('A newer version is stored')).toBeVisible();
    await page.getByRole('button', { name: 'Reload and compare' }).click();
    await expect(page.getByRole('region', { name: 'Stored version' })).toBeVisible();
  };
  try {
    await page.setViewportSize({ width: 1280, height: 1000 });
    await connect(page);
    await page.goto('/#/agents/workflows');

    // Opened without unknown keys; elsewhere a version with one is stored.
    await page.getByRole('button', { name: `Edit ${id}` }).click();
    await expect(canvas(page)).toBeVisible();
    await expect(note).toHaveCount(0);
    changeElsewhere({ ...plain, nodes: [{ id: 'pause', kind: 'wait', secs: 6 }] });
    addColour();
    const second = version();
    await nodeOn(page, 'pause').click();
    await panel(page).getByRole('textbox', { name: 'Wait (seconds)' }).fill('7');
    await conflictThenReload();
    await page.getByRole('button', { name: 'Keep my changes' }).click();
    // The keys of the version the save now starts from are named, and Save asks before it drops them.
    await expect(note).toContainText('unknown key: colour');
    await save.click();
    await expect(ask).toContainText('colour');
    await ask.getByRole('button', { name: 'Keep editing' }).click();
    expect(version()).toBe(second);
    await save.click();
    await ask.getByRole('button', { name: 'Save without them' }).click();
    await expect(canvas(page)).toHaveCount(0);
    await expect.poll(version).toBe(second + 1);
    expect(body()).not.toContain('teal');
    expect(JSON.parse(body()).nodes[0].secs).toBe(7);

    // The reverse: opened with an unknown key; the version stored since has none, and Take makes it the base.
    addColour();
    await page.getByRole('button', { name: `Edit ${id}` }).click();
    await expect(note).toContainText('unknown key: colour');
    changeElsewhere({ ...plain, nodes: [{ id: 'pause', kind: 'wait', secs: 8 }] });
    const fourth = version();
    await nodeOn(page, 'pause').click();
    await panel(page).getByRole('textbox', { name: 'Wait (seconds)' }).fill('9');
    await conflictThenReload(true);
    await page.getByRole('button', { name: 'Take the stored version' }).click();
    await expect(note).toHaveCount(0);
    await expect(panel(page).getByRole('textbox', { name: 'Wait (seconds)' })).toHaveValue('8');
    // A save of the stored body as it is stores nothing, so change it once more.
    await panel(page).getByRole('textbox', { name: 'Wait (seconds)' }).fill('10');
    await save.click();
    await expect(canvas(page)).toHaveCount(0);
    await expect(ask).toHaveCount(0);
    await expect.poll(version).toBe(fourth + 1);
    expect(JSON.parse(body()).nodes[0].secs).toBe(10);
  } finally {
    db.close();
  }
});

test('10-R2 finding A2: Close, Edit of another row and New workflow ask before they drop an unsaved canvas; the last Edit clicked opens', async ({ page }) => {
  test.setTimeout(150_000);
  const unloadWarns = () => page.evaluate(() => {
    const event = new Event('beforeunload', { cancelable: true });
    window.dispatchEvent(event);
    return event.defaultPrevented;
  });
  storeWorkflow({ id: 'e2e-asks', name: 'E2E asks', nodes: [{ id: 'pause', kind: 'wait', secs: 5 }] });
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  await page.goto('/#/agents/workflows');
  const question = page.getByRole('dialog', { name: 'Discard the workflow changes?' });
  const close = page.getByRole('button', { name: 'Close', exact: true });
  const secs = panel(page).getByRole('textbox', { name: 'Wait (seconds)' });

  // Without changes nothing is asked.
  await page.getByRole('button', { name: 'Edit e2e-asks' }).click();
  await expect(canvas(page)).toBeVisible();
  expect(await unloadWarns()).toBe(false);
  await close.click();
  await expect(question).toHaveCount(0);
  await expect(canvas(page)).toHaveCount(0);

  // With a change: Close asks; Keep editing keeps the draft.
  await page.getByRole('button', { name: 'Edit e2e-asks' }).click();
  await nodeOn(page, 'pause').click();
  await secs.fill('7');
  expect(await unloadWarns()).toBe(true);
  await close.click();
  await expect(question).toBeVisible();
  await question.getByRole('button', { name: 'Keep editing' }).click();
  await expect(question).toHaveCount(0);
  expect((await definition(page)).nodes[0]?.secs).toBe(7);

  // Another workflow asked for (by its address; the blade covers the list) asks too, and keeps the draft when told so.
  await openByAddress(page, 'e2e-release');
  await expect(question).toBeVisible();
  await question.getByRole('button', { name: 'Keep editing' }).click();
  expect((await definition(page)).id).toBe('e2e-asks');
  expect((await definition(page)).nodes[0]?.secs).toBe(7);

  // Close asks; Discard closes, and New workflow then opens a new one.
  await close.click();
  await expect(question).toBeVisible();
  await question.getByRole('button', { name: 'Discard' }).click();
  await expect(question).toHaveCount(0);
  await expect(canvas(page)).toHaveCount(0);
  await page.getByRole('button', { name: 'New workflow' }).click();
  await expect.poll(async () => (await definition(page)).id).toBe('new-workflow');
  expect(await unloadWarns()).toBe(false);
  await close.click();
  await expect(canvas(page)).toHaveCount(0);

  // Two Edit clicks on different rows: the last one clicked opens, also when the first answer comes later.
  await page.route(TOOL, async (route) => {
    const sent = route.request().postData() ?? '';
    if (sent.includes('workflowShow') && sent.includes('e2e-release')) await new Promise((done) => setTimeout(done, 2_500));
    await route.continue();
  });
  await page.getByRole('button', { name: 'Edit e2e-release' }).click();
  await page.getByRole('button', { name: 'Edit e2e-asks' }).click();
  await expect.poll(async () => (await definition(page)).id).toBe('e2e-asks');
  await page.waitForTimeout(3_500);
  expect((await definition(page)).id).toBe('e2e-asks');
  await expect(question).toHaveCount(0);
  await page.unroute(TOOL);
});

test('10-R3 finding A1: Close and Discard drop an Edit whose answer is still on its way', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'e2e-late', name: 'E2E late', nodes: [{ id: 'pause', kind: 'wait', secs: 5 }] });
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  await page.goto('/#/agents/workflows');
  const question = page.getByRole('dialog', { name: 'Discard the workflow changes?' });
  const close = page.getByRole('button', { name: 'Close', exact: true });
  const secs = panel(page).getByRole('textbox', { name: 'Wait (seconds)' });
  await page.route(TOOL, async (route) => {
    const sent = route.request().postData() ?? '';
    if (sent.includes('workflowShow') && sent.includes('e2e-release')) await new Promise((done) => setTimeout(done, 2_500));
    await route.continue();
  });

  // Edit of another row, then Close before its answer came: the designer stays closed.
  await page.getByRole('button', { name: 'Edit e2e-late' }).click();
  await expect.poll(async () => (await definition(page)).id).toBe('e2e-late');
  await openByAddress(page, 'e2e-release');
  await close.click();
  await expect(canvas(page)).toHaveCount(0);
  await page.waitForTimeout(3_500);
  await expect(canvas(page)).toHaveCount(0);
  await expect(question).toHaveCount(0);

  // With unsaved changes: Close asks; the late answer does not replace the question, and Discard closes.
  await page.getByRole('button', { name: 'Edit e2e-late' }).click();
  await nodeOn(page, 'pause').click();
  await secs.fill('9');
  await openByAddress(page, 'e2e-release');
  await close.click();
  await expect(question).toBeVisible();
  await expect(question).toContainText('closes the designer');
  await page.waitForTimeout(3_500);
  await expect(question).toContainText('closes the designer');
  await question.getByRole('button', { name: 'Discard' }).click();
  await expect(question).toHaveCount(0);
  await expect(canvas(page)).toHaveCount(0);
  await page.waitForTimeout(500);
  await expect(canvas(page)).toHaveCount(0);
  await page.unroute(TOOL);
});

test('10-R2 finding A4: a node id that does not read holds Save with the reason until it is fixed', async ({ page }) => {
  test.setTimeout(120_000);
  await newWorkflow(page);
  const tools = page.getByRole('toolbar', { name: 'Designer tools' });
  const save = page.getByRole('button', { name: 'Save', exact: true });
  await tools.getByRole('button', { name: /^Wait/ }).click();
  await tools.getByRole('button', { name: /^Wait/ }).click();
  await nodeOn(page, 'wait-1').click();
  const id = panel(page).getByRole('textbox', { name: 'Node id' });
  await id.fill('bad id!');
  await expect(id).toHaveAttribute('aria-invalid', 'true');
  await expect(save).toBeDisabled();
  await expect(page.getByText('Not saved yet: Node id of wait-1 does not read (An id is a letter or digit, then up to 63 letters, digits, _ or -.). Fix or clear it to save.')).toBeVisible();
  // Leaving the field keeps the node as it was and Save held.
  await id.press('Tab');
  await expect(save).toBeDisabled();
  expect((await definition(page)).nodes.map((n) => n.id)).toEqual(['wait-1', 'wait-2']);
  await id.fill('wait-2');
  await expect(save).toBeDisabled();
  await expect(page.getByText('Not saved yet: Node id of wait-1 does not read (The id wait-2 is taken.). Fix or clear it to save.')).toBeVisible();
  await id.fill('pause');
  await expect(id).toHaveAttribute('aria-invalid', 'false');
  await expect(save).toBeEnabled();
  await id.press('Enter');
  expect((await definition(page)).nodes.map((n) => n.id)).toEqual(['pause', 'wait-2']);
  // A draft left on another node is not kept: that node shows its own id and Save is free.
  await nodeOn(page, 'wait-2').click();
  await id.fill('');
  await expect(save).toBeDisabled();
  await nodeOn(page, 'pause').click();
  await expect(id).toHaveValue('pause');
  await expect(save).toBeEnabled();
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

// ---------------------------------------------------------------------------------------------
// Live run states and actions on the canvas (SPEC-10 U5; scenarios 5, 6 and 7). The harness's
// remote server hosts the orchestration service (one run at a time) and executes the runs with
// the stand-in runtime: E2E-SLOW-ON-REQUEST takes 30 seconds, E2E-FAIL-ONCE fails the first run.

const TOOL = /\/remote\/tools\/ax_orchestration$/;
const runCanvas = (page: Page) => page.getByRole('group', { name: 'Workflow run canvas' });
const runNode = (page: Page, id: string) => runCanvas(page).locator(`[data-node-id="${id}"]`);
const runPanel = (page: Page) => page.locator('.wf-panel').filter({ has: page.locator('#wf-run-panel-title') });
type NodeStatus = { node: string; state: string; liveState: string; message: string; attempt: number };
type RunStatus = { id: string; state: string; nodes: NodeStatus[] };

function storeWorkflow(body: Record<string, unknown>) {
  const id = String(body.id);
  try { ax('workflow', 'delete', id); } catch { /* not there yet */ }
  const file = path.join(ALPHA_DIR, `${id}.json`);
  fs.writeFileSync(file, JSON.stringify(body));
  ax('workflow', 'create', file, '--create');
}

const startRun = (id: string): string => (JSON.parse(ax('workflow', 'run', id, '--json')) as RunStatus).id;
const runStatus = (id: string): RunStatus => JSON.parse(ax('workflow', 'status', id, '--json')) as RunStatus;
const nodeOf = (run: RunStatus, id: string): NodeStatus => {
  const found = run.nodes.find((n) => n.node === id);
  if (!found) throw new Error(`no node ${id} in ${JSON.stringify(run)}`);
  return found;
};

/** How often the audit trail holds `action` on `subject`. */
const audited = (action: string, subject: string): number =>
  (JSON.parse(ax('audit', '--limit', '200', '--json')) as { action: string; subject: string }[]).filter((e) => e.action === action && e.subject === subject).length;

/** Waits until the server says so: the stories assert the stored state, not only the screen. */
async function serverSays(check: () => void, timeout = 60_000) {
  await expect(async () => check()).toPass({ timeout, intervals: [500, 1_000] });
}

async function openRun(page: Page, workflow: string, run: string) {
  // Another run's drawer closes first.
  const overlay = page.locator('.dialog-overlay');
  if (await overlay.count()) {
    await page.keyboard.press('Escape');
    await expect(overlay).toHaveCount(0);
  }
  await page.goto('/#/agents/workflows');
  const open = page.getByRole('button', { name: `Open ${workflow} run ${run.slice(0, 8)}` });
  await expect(open).toBeVisible({ timeout: 20_000 });
  await open.click();
  await expect(runCanvas(page)).toBeVisible();
}

async function expectState(page: Page, node: string, state: string, label: string, timeout = 45_000) {
  await expect(runNode(page, node)).toHaveAttribute('data-state', state, { timeout });
  await expect(runNode(page, node).locator('.wf-run-label')).toContainText(label);
}

async function shot(page: Page, name: string) {
  await runCanvas(page).scrollIntoViewIfNeeded();
  await page.screenshot({ path: path.join(SHOTS, name), fullPage: false, type: 'jpeg', quality: 70 });
}

test('10-05 scenario 5 and 6: running and queued on the canvas, and Cancel ends the workflow cancelled', async ({ page }) => {
  test.setTimeout(180_000);
  storeWorkflow({ id: 'e2e-live-slow', name: 'E2E live slow', nodes: [
    { id: 'slow-a', kind: 'agent', agent: 'e2e-writer', prompt: 'E2E-SLOW-ON-REQUEST first', retries: 0 },
    { id: 'slow-b', kind: 'agent', agent: 'e2e-writer', prompt: 'E2E-SLOW-ON-REQUEST second', retries: 0 },
    { id: 'end', kind: 'approval', needs: ['slow-a', 'slow-b'] },
  ] });
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  const id = startRun('e2e-live-slow');
  await openRun(page, 'e2e-live-slow', id);
  // One run at a time: one node runs, the other waits in the queue behind it.
  await expect(async () => {
    const states = [await runNode(page, 'slow-a').getAttribute('data-state'), await runNode(page, 'slow-b').getAttribute('data-state')].sort();
    expect(states).toEqual(['queued', 'running']);
  }).toPass({ timeout: 45_000 });
  for (const node of ['slow-a', 'slow-b']) {
    const state = await runNode(page, node).getAttribute('data-state');
    await expect(runNode(page, node).locator('.wf-run-label')).toContainText(state === 'running' ? 'Running' : 'Queued');
  }
  await expectState(page, 'end', 'pending', 'Pending');
  const live = runStatus(id);
  expect(live.nodes.map((n) => n.liveState).sort()).toEqual(['pending', 'queued', 'running']);
  // The list says the same in words.
  await expect(page.getByRole('region', { name: 'Nodes as a list' })).toContainText(/Running/);
  await expect(page.getByRole('region', { name: 'Nodes as a list' })).toContainText(/Queued/);
  await shot(page, 'run-running-queued-1280.jpg');

  // Cancel the run, with the key, after a question; once.
  await runNode(page, 'slow-a').focus();
  await page.keyboard.press('x');
  const ask = page.getByRole('dialog', { name: 'Cancel this run of e2e-live-slow?' });
  await expect(ask).toBeVisible();
  await ask.getByRole('button', { name: 'Cancel the run' }).dblclick();
  await expect(ask).toHaveCount(0);
  await serverSays(() => {
    const run = runStatus(id);
    expect(run.state).toBe('cancelled');
    expect(nodeOf(run, 'slow-a').state).toBe('cancelled');
    expect(nodeOf(run, 'slow-b').state).toBe('cancelled');
  });
  await expectState(page, 'slow-a', 'cancelled', 'Cancelled');
  await expectState(page, 'slow-b', 'cancelled', 'Cancelled');
  await expect(page.locator('.wf-run-state')).toContainText('Cancelled');
  await expect(page.getByRole('button', { name: 'Cancel run' })).toBeDisabled();
  await expect(page.getByText('The run ended; it is no longer read again.')).toBeVisible();
  expect(audited('workflow.cancel', id)).toBe(1);
  await shot(page, 'run-cancelled-1280.jpg');
});

test('10-05: an approval node waits (approval-required), a guard not met is skipped, Approve completes and Reject fails with the reason', async ({ page }) => {
  test.setTimeout(180_000);
  storeWorkflow({ id: 'e2e-live-gate', name: 'E2E live gate', nodes: [
    { id: 'write', kind: 'agent', agent: 'e2e-writer', prompt: 'write the notes', retries: 0 },
    { id: 'gate', kind: 'approval', needs: ['write'] },
    { id: 'fallback', kind: 'agent', agent: 'e2e-writer', prompt: 'write it again', needs: ['write'], when: { node: 'write', outcome: 'failed' } },
  ] });
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  const first = startRun('e2e-live-gate');
  await openRun(page, 'e2e-live-gate', first);
  await expectState(page, 'write', 'completed', 'Completed');
  await expectState(page, 'gate', 'approval-required', 'Approval required');
  await expectState(page, 'fallback', 'skipped', 'Skipped');
  // Nothing to do for a completed node; Approve and Reject on the waiting one.
  await runNode(page, 'write').click();
  await expect(runPanel(page)).toContainText('Nothing to do for this node in its state.');
  await runNode(page, 'gate').click();
  await expect(runPanel(page).getByRole('button', { name: 'Reject gate' })).toBeVisible();
  await shot(page, 'run-approval-required-1280.jpg');
  await runPanel(page).getByRole('button', { name: 'Approve gate' }).click();
  const ask = page.getByRole('dialog', { name: 'Approve gate?' });
  await ask.getByRole('button', { name: 'Approve' }).click();
  await serverSays(() => {
    const run = runStatus(first);
    expect(run.state).toBe('completed');
    expect(nodeOf(run, 'gate').state).toBe('completed');
    expect(nodeOf(run, 'fallback').state).toBe('skipped');
  });
  await expectState(page, 'gate', 'completed', 'Completed');
  await expect(page.locator('.wf-run-state')).toContainText('Completed');
  await shot(page, 'run-completed-skipped-1280.jpg');

  // A second run: Reject with the key and a reason.
  const second = startRun('e2e-live-gate');
  await openRun(page, 'e2e-live-gate', second);
  await expectState(page, 'gate', 'approval-required', 'Approval required');
  await runNode(page, 'gate').focus();
  await page.keyboard.press('Enter');
  await page.keyboard.press('r');
  const reject = page.getByRole('dialog', { name: 'Reject gate?' });
  await reject.getByRole('textbox').fill('not before the release');
  await reject.getByRole('button', { name: 'Reject', exact: true }).click();
  await serverSays(() => {
    const run = runStatus(second);
    expect(run.state).toBe('failed');
    expect(nodeOf(run, 'gate').state).toBe('failed');
    expect(nodeOf(run, 'gate').message).toContain('not before the release');
  });
  await expectState(page, 'gate', 'failed', 'Failed');
  await expect(runPanel(page)).toContainText('Error: rejected by');
  await expect(runPanel(page)).toContainText('not before the release');
  await expect(page.getByRole('region', { name: 'Nodes as a list' })).toContainText('not before the release');
  await shot(page, 'run-rejected-1280.jpg');
});

test('10-05: an agent node whose run waits for run approval is approved and rejected from the canvas', async ({ page }) => {
  test.setTimeout(180_000);
  fs.writeFileSync(path.join(ALPHA_DIR, 'e2e-gated.yaml'), [
    'id: e2e-gated', 'name: e2e-gated', 'description: Asks before each run', 'vendor: claude',
    'executionPolicy: { requiresApproval: true }',
    'grants: { network: unenforced-accepted, filesystem: unenforced-accepted, tools: unenforced-accepted, git: unenforced-accepted, deploy: unenforced-accepted }', '',
  ].join('\n'));
  try { ax('agent', 'create', path.join(ALPHA_DIR, 'e2e-gated.yaml')); } catch { /* there already */ }
  ax('agent', 'enable', 'e2e-gated');
  storeWorkflow({ id: 'e2e-live-asks', name: 'E2E live asks', nodes: [
    { id: 'yes', kind: 'agent', agent: 'e2e-gated', prompt: 'say yes', retries: 0 },
    { id: 'no', kind: 'agent', agent: 'e2e-gated', prompt: 'say no', retries: 0 },
    { id: 'end', kind: 'approval', needs: ['yes', 'no'] },
  ] });
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  const id = startRun('e2e-live-asks');
  await openRun(page, 'e2e-live-asks', id);
  await expectState(page, 'yes', 'approval-required', 'Approval required');
  await expectState(page, 'no', 'approval-required', 'Approval required');
  expect(nodeOf(runStatus(id), 'yes').state).toBe('running');
  await runNode(page, 'yes').click();
  await runPanel(page).getByRole('button', { name: 'Approve yes' }).click();
  await page.getByRole('dialog', { name: 'Approve yes?' }).getByRole('button', { name: 'Approve' }).click();
  await serverSays(() => expect(nodeOf(runStatus(id), 'yes').state).toBe('completed'));
  await expectState(page, 'yes', 'completed', 'Completed');

  await runNode(page, 'no').click();
  await runPanel(page).getByRole('button', { name: 'Reject no' }).click();
  const reject = page.getByRole('dialog', { name: 'Reject no?' });
  await reject.getByRole('textbox').fill('not this week');
  await reject.getByRole('button', { name: 'Reject', exact: true }).click();
  await serverSays(() => {
    const run = runStatus(id);
    expect(nodeOf(run, 'no').state).toBe('failed');
    expect(nodeOf(run, 'no').message).toContain('not this week');
    expect(nodeOf(run, 'end').state).toBe('skipped');
    expect(run.state).toBe('failed');
  });
  await expectState(page, 'no', 'failed', 'Failed');
  await expectState(page, 'end', 'skipped', 'Skipped');
});

test('10-05 scenario 7: a failed node shows its error and Retry runs it again', async ({ page }) => {
  test.setTimeout(180_000);
  storeWorkflow({ id: 'e2e-live-flaky', name: 'E2E live flaky', nodes: [
    { id: 'flaky', kind: 'agent', agent: 'e2e-writer', prompt: 'E2E-FAIL-ONCE please', retries: 0 },
    { id: 'after', kind: 'wait', secs: 1, needs: ['flaky'] },
  ] });
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  const id = startRun('e2e-live-flaky');
  await openRun(page, 'e2e-live-flaky', id);
  await expectState(page, 'flaky', 'failed', 'Failed');
  await expectState(page, 'after', 'skipped', 'Skipped');
  await serverSays(() => expect(runStatus(id).state).toBe('failed'));
  await runNode(page, 'flaky').click();
  await expect(runPanel(page)).toContainText('Error:');
  await expect(page.locator('.wf-run-state')).toContainText('Failed');
  await shot(page, 'run-failed-1280.jpg');
  // Retry once, even when pressed twice: one new attempt.
  await runPanel(page).getByRole('button', { name: 'Retry flaky' }).dblclick();
  await serverSays(() => {
    const run = runStatus(id);
    expect(run.state).toBe('completed');
    expect(nodeOf(run, 'flaky').attempt).toBe(2);
    expect(nodeOf(run, 'after').state).toBe('completed');
  });
  await expectState(page, 'flaky', 'completed', 'Completed');
  expect(audited('workflow.retry', id)).toBe(1);
});

test('10-05: a used-up budget blocks a node with its reason; Cancel, then Retry once the budget allows it', async ({ page }) => {
  test.setTimeout(180_000);
  storeWorkflow({ id: 'e2e-live-budget', name: 'E2E live budget', nodes: [
    { id: 'spend', kind: 'agent', agent: 'e2e-writer', prompt: 'spend', retries: 0 },
    { id: 'after', kind: 'wait', secs: 1, needs: ['spend'] },
  ] });
  // The seeded runs already used up one run per day.
  ax('run', 'budget', '--max-runs-per-day', '1');
  try {
    await page.setViewportSize({ width: 1280, height: 1000 });
    await connect(page);
    const id = startRun('e2e-live-budget');
    await serverSays(() => expect(nodeOf(runStatus(id), 'spend').state).toBe('blocked'));
    await openRun(page, 'e2e-live-budget', id);
    await expectState(page, 'spend', 'blocked', 'Blocked');
    await runNode(page, 'spend').click();
    await expect(runPanel(page)).toContainText('Reason:');
    await expect(runPanel(page)).toContainText(/budget|limit/i);
    await expect(runPanel(page).getByRole('button', { name: 'Retry spend' })).toBeVisible();
    await shot(page, 'run-blocked-1280.jpg');
    // Scenario 6: cancelling ends the blocked node and the workflow cancelled.
    await page.getByRole('button', { name: 'Cancel run' }).click();
    await page.getByRole('dialog', { name: 'Cancel this run of e2e-live-budget?' }).getByRole('button', { name: 'Cancel the run' }).click();
    await serverSays(() => {
      const run = runStatus(id);
      expect(run.state).toBe('cancelled');
      expect(nodeOf(run, 'spend').state).toBe('cancelled');
    });
    await expectState(page, 'spend', 'cancelled', 'Cancelled');
    // Scenario 7: with the budget raised, Retry (by its key) reopens the run and it completes.
    ax('run', 'budget', '--clear');
    await runNode(page, 'spend').focus();
    await page.keyboard.press('Enter');
    await page.keyboard.press('t');
    await serverSays(() => {
      const run = runStatus(id);
      expect(run.state).toBe('completed');
      expect(nodeOf(run, 'spend').state).toBe('completed');
    });
    await expectState(page, 'spend', 'completed', 'Completed');
  } finally {
    ax('run', 'budget', '--clear');
  }
});

test('10-05: a refused read shows its error, never an empty graph; a refused action shows the server text', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'e2e-live-refused', name: 'E2E live refused', nodes: [{ id: 'gate', kind: 'approval' }, { id: 'pause', kind: 'wait', secs: 1, needs: ['gate'] }] });
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  const id = startRun('e2e-live-refused');
  // The read is frozen at its first answer, so the screen still offers Approve after another person answered.
  let frozen: unknown = null;
  let refuse = false;
  await page.route(TOOL, async (route) => {
    const args = route.request().postDataJSON() as { arguments?: { action?: string }; action?: string };
    const action = args.arguments?.action ?? args.action;
    if (action !== 'workflowRun') return route.continue();
    if (refuse) return route.fulfill({ json: { isError: true, text: 'workflow run read refused by the e2e story', structuredContent: null } });
    if (frozen) return route.fulfill({ json: frozen });
    const real = await route.fetch();
    frozen = await real.json();
    return route.fulfill({ json: frozen });
  });
  await openRun(page, 'e2e-live-refused', id);
  await expectState(page, 'gate', 'approval-required', 'Approval required');
  ax('workflow', 'approve', id, 'gate');
  await runNode(page, 'gate').click();
  await runPanel(page).getByRole('button', { name: 'Approve gate' }).click();
  await page.getByRole('dialog', { name: 'Approve gate?' }).getByRole('button', { name: 'Approve' }).click();
  await expect(page.locator('.wf-run-said').and(page.getByRole('alert'))).toContainText('not waiting for approval');
  // The next read is refused (review 10-R10 A1): the last read stays, with an alert that says why
  // and that it is the last read; never an empty graph.
  refuse = true;
  const stale = page.locator('[data-field="stale-read"]');
  await expect(stale).toContainText('The workflow run could not be read again: workflow run read refused by the e2e story', { timeout: 15_000 });
  await expect(stale).toHaveAttribute('role', 'alert');
  await expect(runCanvas(page)).toHaveCount(1);
  // Opened again while every read is refused, the first read fails: its error and Try again, and no graph.
  await page.keyboard.press('Escape');
  await expect(page.locator('.dialog-overlay')).toHaveCount(0);
  await page.getByRole('button', { name: `Open e2e-live-refused run ${id.slice(0, 8)}` }).click();
  await expect(page.getByRole('alert').filter({ hasText: 'workflow run read refused by the e2e story' })).toBeVisible({ timeout: 15_000 });
  await expect(stale).toHaveCount(0);
  await expect(runCanvas(page)).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Try again' })).toBeVisible();
  await page.unroute(TOOL);
});

for (const theme of ['dark', 'light'] as const) {
  for (const size of WIDTHS) {
    test(`10-05: the run view at ${size.width} px in the ${theme} theme: axe clean, no sideways scroll`, async ({ page }) => {
      test.setTimeout(120_000);
      await page.addInitScript((value) => window.localStorage.setItem('ax-admin:theme', value), theme);
      await page.setViewportSize(size);
      await connect(page);
      // The seeded run of e2e-release: write completed, sign-off waits for approval.
      const seeded = (JSON.parse(ax('workflow', 'runs', 'e2e-release', '--json')) as RunStatus[] | { workflowRuns?: RunStatus[] });
      const runs = Array.isArray(seeded) ? seeded : seeded.workflowRuns ?? [];
      const waiting = runs.find((r) => r.state === 'running');
      expect(waiting, 'the seeded run of e2e-release still waits').toBeTruthy();
      await openRun(page, 'e2e-release', waiting!.id);
      await expectState(page, 'sign-off', 'approval-required', 'Approval required');
      await runNode(page, 'sign-off').click();
      await expect(runPanel(page).getByRole('button', { name: 'Approve sign-off' })).toBeVisible();
      await noSidewaysScroll(page, `run view at ${size.width} ${theme}`);
      await axeClean(page, `run view at ${size.width} ${theme}`);
      await shot(page, `run-view-${theme}-${size.width}.jpg`);
    });
  }
}

// The Website Maintainer reference workflow (SPEC-10 U7, scenario 10; AOO-10-06). The admin has no
// install screen for workflow templates, so the story installs the agent templates and the workflow
// template with `ax`, as an operator would, and gives the agents their vendor and grants. A spec change
// is recorded as `spec.updated` by the server's orchestration service, and the paused event schedule,
// once resumed, starts the workflow. The stand-in `claude` answers each step with the JSON its output
// schema asks for, and its deploy step only appends a line to claude.deploys. The recorded run is
// saved as evidence/10/website-maintainer-run.json.

const WEBSITE = 'website-maintainer';
const ON_SPEC = 'website-maintainer-workflow-on-spec-updated';
type WebsiteNode = NodeStatus & { output?: Record<string, unknown> };
type WebsiteRun = { id: string; state: string; triggerKind: string; scheduleId?: string; nodes: WebsiteNode[] };

const deploys = (): number => {
  const file = path.join(path.dirname(ALPHA_DIR), 'bin', 'claude.deploys');
  return fs.existsSync(file) ? fs.readFileSync(file, 'utf8').split('\n').filter(Boolean).length : 0;
};
const websiteRuns = (): WebsiteRun[] => {
  const listed = JSON.parse(ax('workflow', 'runs', WEBSITE, '--json')) as WebsiteRun[] | { workflowRuns?: WebsiteRun[] };
  return Array.isArray(listed) ? listed : listed.workflowRuns ?? [];
};
const websiteStatus = (id: string): WebsiteRun => JSON.parse(ax('workflow', 'status', id, '--json')) as WebsiteRun;
const websiteNode = (run: WebsiteRun, id: string): WebsiteNode => nodeOf(run as unknown as RunStatus, id) as WebsiteNode;

/** What an operator does after `ax agent install`: a vendor, the grants for what the runtime does not enforce, and the deploy permission on the deployer only. */
function prepareWebsiteAgents() {
  for (const id of ['website-maintainer', 'website-deployer']) {
    ax('agent', 'install', id);
    const shown = JSON.parse(ax('agent', 'show', id, '--json')) as { definition?: Record<string, unknown> } & Record<string, unknown>;
    const definition: Record<string, unknown> = { ...(shown.definition ?? shown) };
    definition.vendor = 'claude';
    definition.grants = { network: 'unenforced-accepted', filesystem: 'unenforced-accepted', tools: 'unenforced-accepted', git: 'unenforced-accepted', deploy: 'unenforced-accepted' };
    if (id === 'website-deployer') definition.permissions = { ...((definition.permissions as Record<string, unknown>) ?? {}), deploy: true };
    const file = path.join(ALPHA_DIR, `${id}.agent.json`);
    fs.writeFileSync(file, JSON.stringify(definition));
    ax('agent', 'update', id, file);
    ax('agent', 'enable', id);
  }
}

/** A recorded run for the evidence: node states and outputs, no machine paths and no actors. */
function recorded(run: WebsiteRun) {
  return {
    id: run.id,
    state: run.state,
    trigger: run.triggerKind,
    schedule: run.scheduleId ?? null,
    nodes: run.nodes.map((n) => ({ node: n.node, state: n.state, liveState: n.liveState, attempt: n.attempt, message: n.message, output: n.output ?? null })),
  };
}

test('10-06 scenario 10: the Website Maintainer runs end to end from a spec change, and ends after inspect when nothing needs an update', async ({ page }) => {
  test.setTimeout(300_000);
  prepareWebsiteAgents();
  const installed = ax('workflow', 'template', 'install', WEBSITE);
  expect(installed).toContain(`Stored schedule ${ON_SPEC} (paused).`);
  ax('schedule', 'resume', ON_SPEC);
  const before = deploys();

  // A spec change: ax records spec.updated and the resumed event schedule starts the workflow.
  ax('spec-import', JSON.stringify({ projectId: 'alpha', specId: 'website-copy', specTitle: 'Website copy', specBody: '# Website copy\n\nThe install page names the current command.', sessionId: 'e2e', turnId: 'website-1' }));
  let id = '';
  await serverSays(() => {
    const started = websiteRuns().find((r) => r.triggerKind === 'spec.updated');
    expect(started, 'a workflow run started by spec.updated').toBeTruthy();
    id = started!.id;
  }, 90_000);
  expect(websiteStatus(id).scheduleId).toBe(ON_SPEC);

  // The stored state first: a node that failed is named with its message.
  await serverSays(() => {
    const run = websiteStatus(id);
    expect(run.nodes.filter((n) => n.state === 'failed').map((n) => `${n.node}: ${n.message}`), JSON.stringify(run)).toEqual([]);
    expect(websiteNode(run, 'approve').liveState, JSON.stringify(run)).toBe('approval-required');
  }, 120_000);
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  await openRun(page, WEBSITE, id);
  await expectState(page, 'approve', 'approval-required', 'Approval required');
  for (const step of ['inspect', 'update', 'validate']) await expectState(page, step, 'completed', 'Completed');
  await expectState(page, 'deploy', 'pending', 'Pending');
  expect(deploys(), 'nothing is deployed before the approval').toBe(before);
  const waiting = websiteStatus(id);
  expect(websiteNode(waiting, 'inspect').output).toEqual({ needsUpdate: true, summary: 'e2e: the install page names an old command' });
  expect(websiteNode(waiting, 'update').output).toEqual({ changed: true, files: ['site/install.md'] });
  expect(websiteNode(waiting, 'validate').output).toEqual({ passed: true, report: 'e2e: build and link check passed' });
  await shot(page, 'website-maintainer-approval-1280.jpg');

  // A person approves on the canvas; the deploy step runs once.
  await runNode(page, 'approve').click();
  await runPanel(page).getByRole('button', { name: 'Approve approve' }).click();
  await page.getByRole('dialog', { name: 'Approve approve?' }).getByRole('button', { name: 'Approve' }).click();
  await serverSays(() => {
    const run = websiteStatus(id);
    expect(run.state).toBe('completed');
    for (const step of ['inspect', 'update', 'validate', 'approve', 'deploy']) expect(websiteNode(run, step).state, step).toBe('completed');
  }, 90_000);
  await expectState(page, 'deploy', 'completed', 'Completed');
  await expect(page.locator('.wf-run-state')).toContainText('Completed');
  const done = websiteStatus(id);
  expect(websiteNode(done, 'deploy').output).toEqual({ deployed: true, report: 'e2e stand-in deploy: nothing left this machine' });
  expect(deploys(), 'deployed once, by the stand-in').toBe(before + 1);
  expect(audited('workflow.approve', id)).toBe(1);
  await shot(page, 'website-maintainer-run-1280.jpg');

  // Nothing needs an update: completed after inspect, the rest skipped, nothing deployed.
  const quiet = (JSON.parse(ax('workflow', 'run', WEBSITE, '--input', 'E2E-NEEDS-UPDATE:false', '--json')) as WebsiteRun).id;
  await serverSays(() => {
    const run = websiteStatus(quiet);
    expect(run.state).toBe('completed');
    expect(websiteNode(run, 'inspect').output).toEqual({ needsUpdate: false, summary: 'e2e: the site matches the product' });
    for (const step of ['update', 'validate', 'approve', 'deploy']) expect(websiteNode(run, step).state, step).toBe('skipped');
  }, 90_000);
  await openRun(page, WEBSITE, quiet);
  for (const step of ['update', 'validate', 'approve', 'deploy']) await expectState(page, step, 'skipped', 'Skipped');
  expect(deploys(), 'no second deploy').toBe(before + 1);
  await shot(page, 'website-maintainer-no-update-1280.jpg');

  // The evidence: both runs and the audit lines about them, without actors or machine paths.
  const subjects = new Set([WEBSITE, id, quiet, ON_SPEC, 'website-maintainer-workflow-every-30-minutes', 'website-maintainer', 'website-deployer']);
  const audit = (JSON.parse(ax('audit', '--limit', '500', '--json')) as { action: string; subject: string; detail?: string }[])
    .filter((e) => subjects.has(e.subject))
    .reverse()
    .map((e) => ({ action: e.action, subject: e.subject, detail: e.detail ?? '' }));
  const evidence = {
    note: 'Recorded by e2e/workflow-designer.spec.ts with tools/ax-admin-e2e.sh: the stand-in claude runtime answered each step, its deploy step deployed nothing, and no step used the network.',
    template: WEBSITE,
    startedBy: { event: 'spec.updated', schedule: ON_SPEC },
    deploysByTheStandIn: deploys() - before,
    runs: [recorded(done), recorded(websiteStatus(quiet))],
    audit,
  };
  const sandbox = path.dirname(ALPHA_DIR);
  const text = JSON.stringify(evidence, null, 2).split(sandbox).join('<sandbox>').split(process.env.HOME ?? '<no home>').join('<home>');
  fs.writeFileSync(path.join(SHOTS, 'website-maintainer-run.json'), `${text}\n`);
});

// Review round 4 of SPEC-10: a save on its way locks the designer and closes only its own editor;
// a Check answer belongs to the canvas it checked; a run's question closes when its node moves on.

/** Holds the first `times` calls of `action` for `ms` before they go to the server. */
const delayCalls = (page: Page, action: string, ms: number, times = Number.POSITIVE_INFINITY) => {
  let held = 0;
  return page.route(TOOL, async (route) => {
    const sent = route.request().postData() ?? '';
    if (sent.includes(`"${action}"`) && held < times) {
      held += 1;
      await new Promise((done) => setTimeout(done, ms));
    }
    await route.continue();
  });
};

const storedBody = (id: string): { nodes: { id: string; secs?: number }[] } => {
  const db = openAxDb(ALPHA_DIR);
  try {
    return JSON.parse(String((db.prepare('SELECT body FROM orch_workflows WHERE id = ?').get(id) as { body: string }).body));
  } finally {
    db.close();
  }
};

test('10-R4 findings A1 and A2: while a save is on its way the designer is locked, and Close, Edit and New wait for it', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'e2e-r4a', name: 'E2E r4a', nodes: [{ id: 'pause', kind: 'wait', secs: 5 }] });
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  await page.goto('/#/agents/workflows');
  const question = page.getByRole('dialog', { name: 'Discard the workflow changes?' });
  const secs = panel(page).getByRole('textbox', { name: 'Wait (seconds)' });
  await page.getByRole('button', { name: 'Edit e2e-r4a' }).click();
  await nodeOn(page, 'pause').click();
  await secs.fill('7');
  await delayCalls(page, 'workflowSave', 3_000);
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Saving…' })).toBeVisible();

  // Nothing on the canvas, its panel or its source changes while the save is on its way.
  await expect(secs).toBeDisabled();
  await expect(source(page)).toBeDisabled();
  await expect(page.getByRole('toolbar', { name: 'Designer tools' }).getByRole('button', { name: /^Agent/ })).toBeDisabled();
  await expect(page.getByRole('button', { name: 'Check', exact: true })).toBeDisabled();
  // Close, Edit of a row and New workflow wait for the save; nothing offers to discard it.
  await expect(page.getByRole('button', { name: 'Close', exact: true })).toBeDisabled();
  await expect(page.getByRole('button', { name: 'New workflow' })).toBeDisabled();
  await expect(page.getByRole('button', { name: 'Edit e2e-release' })).toBeDisabled();
  await expect(page.getByRole('status').filter({ hasText: 'wait for the save to finish' })).toBeVisible();
  await expect(question).toHaveCount(0);

  // The save answers: its own editor closes, and what was stored is what was shown when Save was pressed.
  await expect(canvas(page)).toHaveCount(0, { timeout: 15_000 });
  expect(storedBody('e2e-r4a').nodes[0]?.secs).toBe(7);
  await page.unroute(TOOL);

  // Afterwards New workflow opens and stays open.
  await page.getByRole('button', { name: 'New workflow' }).click();
  await expect.poll(async () => (await definition(page)).id).toBe('new-workflow');
  await page.getByRole('toolbar', { name: 'Designer tools' }).getByRole('button', { name: /^Agent/ }).click();
  await page.waitForTimeout(1_000);
  await expect(canvas(page)).toBeVisible();
  expect((await definition(page)).nodes).toHaveLength(1);
  await page.getByRole('button', { name: 'Close', exact: true }).click();
  await question.getByRole('button', { name: 'Discard' }).click();
  await expect(canvas(page)).toHaveCount(0);
});

test('10-R4 finding A3: a Check answer is shown only for the canvas it checked, and a refused save places its problems', async ({ page }) => {
  test.setTimeout(150_000);
  storeWorkflow({ id: 'e2e-r4c', name: 'E2E r4c', nodes: [{ id: 'pause', kind: 'wait', secs: 5 }] });
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  await page.goto('/#/agents/workflows');
  await page.getByRole('button', { name: 'Edit e2e-r4c' }).click();
  await expect(canvas(page)).toBeVisible();
  const tools = page.getByRole('toolbar', { name: 'Designer tools' });
  const check = page.getByRole('button', { name: 'Check', exact: true });
  const problems = page.getByRole('region', { name: /problems? at the last check/ });
  const verdict = (text: RegExp) => page.getByRole('status').filter({ hasText: text });

  // A valid canvas is checked; an agent node without an agent is added before the answer comes.
  await delayCalls(page, 'workflowValidate', 2_500);
  await check.click();
  await tools.getByRole('button', { name: /^Agent/ }).click();
  await page.waitForTimeout(3_500);
  await expect(verdict(/^Valid/)).toHaveCount(0);
  await page.unroute(TOOL);

  // An invalid canvas is checked; the node is removed before the answer comes: no old problems on the new canvas.
  await delayCalls(page, 'workflowValidate', 2_500);
  await check.click();
  await nodeOn(page, 'agent-1').click();
  await tools.getByRole('button', { name: /^Delete selection/ }).click();
  await expect(nodeOn(page, 'agent-1')).toHaveCount(0);
  await page.waitForTimeout(3_500);
  await expect(verdict(/^Not valid/)).toHaveCount(0);
  await expect(problems).toHaveCount(0);
  await page.unroute(TOOL);
  await check.click();
  await expect(verdict(/^Valid\. Order: pause/)).toBeVisible({ timeout: 15_000 });

  // A Check is on its way when a save is refused for its content: the refusal's problems are placed at once.
  await tools.getByRole('button', { name: /^Agent/ }).click();
  await panel(page).getByRole('textbox', { name: 'Agent', exact: true }).fill('e2e-ghost-agent');
  await delayCalls(page, 'workflowValidate', 8_000, 1);
  await check.click();
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByRole('alert').filter({ hasText: 'The workflow was not saved' })).toBeVisible({ timeout: 15_000 });
  await expect(problems).toBeVisible({ timeout: 4_000 });
  await expect(nodeOn(page, 'agent-1').locator('.wf-node-tags')).toContainText('problem');
  await page.unroute(TOOL);
});

test('10-R4 finding A4: the Approve question closes when a poll shows the node no longer waits for approval', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'e2e-r4d', name: 'E2E r4d', nodes: [{ id: 'gate', kind: 'approval' }] });
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  const id = startRun('e2e-r4d');
  await openRun(page, 'e2e-r4d', id);
  await expectState(page, 'gate', 'approval-required', 'Approval required');
  await runNode(page, 'gate').click();
  await page.keyboard.press('a');
  const ask = page.getByRole('dialog', { name: 'Approve gate?' });
  await expect(ask).toBeVisible();
  ax('workflow', 'approve', id, 'gate');
  await expect(runNode(page, 'gate')).toHaveAttribute('data-state', 'completed', { timeout: 20_000 });
  await expect(ask).toHaveCount(0, { timeout: 5_000 });
  await expect(page.locator('.wf-run-said')).toContainText('gate is no longer waiting for approval');
  await expect(page.locator('.wf-run-said')).not.toContainText('Refused');
});

// Review round 5 of SPEC-10: an edit of a stored workflow keeps its id, and a refused Reject keeps
// its dialog and the typed reason.

test('10-R5 finding A1: an edit keeps the stored id, a changed id holds Save, and the save names the stored id', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'e2e-r5a', name: 'E2E r5a', nodes: [{ id: 'first', kind: 'wait', secs: 5 }] });
  storeWorkflow({ id: 'e2e-r5b', name: 'E2E r5b', nodes: [{ id: 'second', kind: 'wait', secs: 6 }] });
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  await page.goto('/#/agents/workflows');
  await page.getByRole('button', { name: 'Edit e2e-r5a' }).click();
  await expect(canvas(page)).toBeVisible();
  const save = page.getByRole('button', { name: 'Save', exact: true });

  // The panel's id field is read-only, as the schedule form's is, and says why.
  const idField = panel(page).getByRole('textbox', { name: 'Workflow id' });
  await expect(idField).toHaveValue('e2e-r5a');
  await expect(idField).toBeDisabled();
  await expect(panel(page)).toContainText('A stored workflow keeps its id');

  // The source can still name another id: Save is held with the reason, and nothing is stored.
  const doc = await definition(page);
  await source(page).fill(JSON.stringify({ ...doc, id: 'e2e-r5b' }, null, 2));
  const held = page.getByRole('status').filter({ hasText: 'A stored workflow keeps its id: this one is e2e-r5a' });
  await expect(held).toBeVisible();
  await expect(held).toContainText('e2e-r5b');
  await expect(save).toBeDisabled();
  expect(storedBody('e2e-r5b').nodes[0]?.id).toBe('second');

  // Back to its own id, the save goes through and names the stored id beside basedOn.
  const sent: string[] = [];
  await page.route(TOOL, async (route) => {
    const body = route.request().postData() ?? '';
    if (body.includes('"workflowSave"')) sent.push(body);
    await route.continue();
  });
  await source(page).fill(JSON.stringify({ ...doc, name: 'E2E r5a renamed' }, null, 2));
  await expect(held).toHaveCount(0);
  await expect(save).toBeEnabled();
  await save.click();
  await expect(canvas(page)).toHaveCount(0, { timeout: 15_000 });
  await page.unroute(TOOL);
  expect(sent).toHaveLength(1);
  const args = JSON.parse(sent[0] ?? '{}') as { arguments?: Record<string, unknown> } & Record<string, unknown>;
  const call = (args.arguments ?? args) as Record<string, unknown>;
  expect(call.id).toBe('e2e-r5a');
  expect(call.basedOn).toBe(1);
  expect(storedBody('e2e-r5a').nodes[0]?.id).toBe('first');
  expect(storedBody('e2e-r5b').nodes[0]?.id).toBe('second');
});

test('10-R5 finding A2, 10-R6 finding 1, 10-R7: a refused Reject keeps its dialog and the typed reason, says why, and a reason over 2000 characters is kept whole and holds Reject, said once at each crossing', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'e2e-r5c', name: 'E2E r5c', nodes: [{ id: 'gate', kind: 'approval' }] });
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  const id = startRun('e2e-r5c');
  await openRun(page, 'e2e-r5c', id);
  await expectState(page, 'gate', 'approval-required', 'Approval required');
  await runNode(page, 'gate').click();
  await page.keyboard.press('r');
  const reject = page.getByRole('dialog', { name: 'Reject gate?' });
  const reason = reject.getByRole('textbox');
  const send = reject.getByRole('button', { name: 'Reject', exact: true });
  const over = reject.locator('[data-field="over"]');
  // Nothing cuts what is pasted (10-R6 finding 1): the field has no maxlength.
  await expect(reason).not.toHaveAttribute('maxlength', /.*/);
  await expect(reject).toContainText('0 of 2000 characters.');
  await expect(over).toHaveAttribute('aria-live', 'polite');
  await expect(over).toBeEmpty();
  const overBy = reject.locator('[data-field="over-by"]');
  await expect(reason).not.toHaveAttribute('aria-describedby', /.*/);
  // More than the limit is kept whole; the dialog says by how much and holds Reject.
  await reason.fill('x'.repeat(2100));
  await expect(reason).toHaveValue('x'.repeat(2100));
  await expect(reject).toContainText('2100 of 2000 characters.');
  await expect(overBy).toContainText('100 characters over the limit.');
  await expect(send).toBeDisabled();
  // 10-R7 finding 3: the invalid field is described by the over-by text.
  await expect(reason).toHaveAttribute('aria-invalid', 'true');
  const describedBy = await reason.getAttribute('aria-describedby');
  expect(describedBy).toBeTruthy();
  await expect(overBy).toHaveAttribute('id', describedBy!);
  // 10-R7 finding 2: the live region says the crossing only, not the count.
  await expect(over).toHaveText('Too long: Reject is held.');
  await expect(over).not.toContainText('over the limit');
  await axeClean(page, 'reject reason over the limit');
  // Typing on while over says nothing new: the live region is unchanged.
  await reason.fill('x'.repeat(2050));
  await expect(overBy).toContainText('50 characters over the limit.');
  await expect(over).toHaveText('Too long: Reject is held.');
  // Counted as the server counts: trimmed, one emoji is one character.
  await reason.fill(`${'\u{1F600}'.repeat(1000)}   `);
  await expect(reject).toContainText('1000 of 2000 characters.');
  await expect(overBy).toHaveCount(0);
  await expect(send).toBeEnabled();
  await expect(reason).not.toHaveAttribute('aria-invalid', /.*/);
  await expect(reason).not.toHaveAttribute('aria-describedby', /.*/);
  // Back within the limit is said once, then the live region clears.
  await expect(over).toHaveText('Within the limit: Reject is available again.');
  await axeClean(page, 'reject reason back within the limit');
  await expect(over).toBeEmpty({ timeout: 10_000 });
  // 10-R7 finding 1: trimmed as Rust trims: U+0085 goes, U+FEFF stays and counts.
  await reason.fill(`${'x'.repeat(2000)}\u0085`);
  await expect(reject).toContainText('2000 of 2000 characters: the limit.');
  await expect(send).toBeEnabled();
  await reason.fill(`${'x'.repeat(2000)}\uFEFF`);
  await expect(reject).toContainText('2001 of 2000 characters.');
  await expect(overBy).toContainText('1 character over the limit.');
  await expect(send).toBeDisabled();

  // The first Reject is refused: the dialog stays open with the reason and says why.
  let refused = 0;
  await page.route(TOOL, async (route) => {
    if ((route.request().postData() ?? '').includes('"workflowReject"') && refused === 0) {
      refused += 1;
      await route.fulfill({ json: { text: 'orchestration: e2e refusal of workflowReject', structuredContent: null, isError: true } });
      return;
    }
    await route.continue();
  });
  await reason.fill('not before the release');
  await reject.getByRole('button', { name: 'Reject', exact: true }).click();
  await expect(reject.getByRole('alert')).toContainText('e2e refusal of workflowReject');
  await expect(reject).toBeVisible();
  await expect(reason).toHaveValue('not before the release');
  expect(nodeOf(runStatus(id), 'gate').state).not.toBe('failed');
  await axeClean(page, 'refused reject dialog');

  // Sent again, it goes through and the dialog closes.
  await reject.getByRole('button', { name: 'Reject', exact: true }).click();
  await expect(reject).toHaveCount(0, { timeout: 15_000 });
  await page.unroute(TOOL);
  await serverSays(() => {
    const run = runStatus(id);
    expect(nodeOf(run, 'gate').state).toBe('failed');
    expect(nodeOf(run, 'gate').message).toContain('not before the release');
  });
});

// ---------------------------------------------------------------------------------------------
// A workflow as the target of a schedule and of an event, made in the admin, and the trigger
// badges in the designer (SPEC-10 U2, AOO-10-02); zoom and pan of the designer (U1, AOO-10-01).

const scheduleShown = (id: string) => JSON.parse(ax('schedule', 'show', id, '--json')) as { schedule: Record<string, unknown>; enabled: boolean; lastFire?: { runId?: string | null } | null };
const dropScheduleIfThere = (id: string) => { if (ax('schedule', 'list').includes(id)) ax('schedule', 'delete', id); };
const schedulesRow = (page: Page, id: string) => page.getByRole('table', { name: 'Schedules' }).getByRole('row').filter({ has: page.getByRole('cell', { name: id, exact: true }) });
const TARGET_SCHEDULES = ['e2e-wf-nightly', 'e2e-wf-needs', 'e2e-wf-on-event'];

test('10-02: a schedule made in the admin starts a workflow; a required input is refused; the event detail and the designer name it', async ({ page }) => {
  test.setTimeout(240_000);
  for (const id of TARGET_SCHEDULES) dropScheduleIfThere(id);
  storeWorkflow({ id: 'e2e-targeted', name: 'E2E targeted', nodes: [{ id: 'ask', kind: 'approval' }] });
  storeWorkflow({ id: 'e2e-needs-input', name: 'E2E needs input', inputs: { site: { type: 'string', required: true } }, nodes: [{ id: 'ask', kind: 'approval' }] });
  try {
    await page.setViewportSize({ width: 1280, height: 1000 });
    await connect(page);
    await page.goto('/#/agents/schedules');
    await page.getByRole('button', { name: 'New schedule' }).click();
    const editor = page.getByRole('dialog', { name: 'New schedule' });
    await editor.getByRole('textbox', { name: 'Id' }).fill('e2e-wf-needs');
    const starts = editor.getByRole('radiogroup', { name: 'Starts' });
    await expect(starts.getByRole('radio', { name: 'Agent' })).toHaveAttribute('aria-checked', 'true');
    await starts.getByRole('radio', { name: 'Workflow' }).click();
    // The agent field gives way to the workflow picker, which lists the stored workflows.
    await expect(editor.getByRole('combobox', { name: 'Agent' })).toHaveCount(0);
    const flow = editor.getByRole('combobox', { name: 'Workflow' });
    await expect(flow.getByRole('option', { name: 'e2e-targeted (E2E targeted)' })).toHaveCount(1);
    await expect(flow.getByRole('option', { name: 'e2e-release (E2E release)' })).toHaveCount(1);
    await expect(editor.getByText('Choose a workflow.')).toBeVisible();
    await flow.selectOption('e2e-needs-input');
    await expect(editor.getByRole('textbox', { name: 'Input' })).toBeVisible();
    await expect(editor.getByRole('textbox', { name: 'Prompt' })).toHaveCount(0);
    await editor.getByRole('radiogroup', { name: 'Trigger' }).getByRole('radio', { name: 'manual' }).click();
    // The server refuses a workflow with a required input that has no default, and its words are shown.
    // Check and preview makes the target check of a save (review 10-R11 S2), so the check says so and
    // Save stays held, instead of a check that passes and a save that is then refused.
    await editor.getByRole('button', { name: 'Check and preview' }).click();
    const refused = editor.getByRole('alert').filter({ hasText: 'requires input site' });
    await expect(refused).toBeVisible();
    await expect(editor.getByRole('region', { name: 'Preview' })).toHaveCount(0);
    await expect(editor.getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
    expect(ax('schedule', 'list')).not.toContain('e2e-wf-needs');
    await axeClean(page, 'schedule editor with a workflow target');

    // Another workflow, an input and a cron: stored as `workflow`, without an agent.
    await editor.getByRole('textbox', { name: 'Id' }).fill('e2e-wf-nightly');
    await flow.selectOption('e2e-targeted');
    await editor.getByRole('textbox', { name: 'Input' }).fill('nightly release');
    await editor.getByRole('radiogroup', { name: 'Trigger' }).getByRole('radio', { name: 'cron' }).click();
    await editor.getByRole('textbox', { name: 'Cron expression' }).fill('0 3 * * *');
    await editor.getByRole('button', { name: 'Check and preview' }).click();
    await expect(editor.getByRole('region', { name: 'Preview' })).toContainText('Next ten');
    await editor.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(page.getByText('The schedule was stored, paused.')).toBeVisible();
    const stored = scheduleShown('e2e-wf-nightly');
    expect(stored.schedule.workflow).toBe('e2e-targeted');
    expect(stored.schedule.agent).toBeUndefined();
    expect(stored.schedule.prompt).toBe('nightly release');
    expect(stored.enabled).toBe(false);

    // The list says what it starts, as a link to the workflow; the drawer too.
    const row = schedulesRow(page, 'e2e-wf-nightly');
    await expect(row.locator('[data-field="target"]')).toHaveText('workflow e2e-targeted');
    await expect(row.getByRole('link', { name: 'Open workflow e2e-targeted in the designer' })).toHaveAttribute('href', `#/agents/workflows/${encodeURIComponent('workflow:e2e-targeted')}`);
    await row.getByRole('button', { name: 'Open e2e-wf-nightly' }).click();
    const drawer = page.getByRole('dialog', { name: 'e2e-wf-nightly' });
    await expect(drawer.getByRole('region', { name: 'What e2e-wf-nightly does' })).toContainText('Starts: workflow e2e-targeted');
    await expect(drawer.getByRole('region', { name: 'History of e2e-wf-nightly' })).toContainText('This schedule has started no workflow run yet.');
    await axeClean(page, 'schedule drawer of a workflow schedule');
    await page.keyboard.press('Escape');

    // Edit reads the stored target back: Workflow, with its workflow chosen; what it starts stays.
    await row.getByRole('button', { name: 'Edit e2e-wf-nightly' }).click();
    const edit = page.getByRole('dialog', { name: 'Edit e2e-wf-nightly' });
    const editStarts = edit.getByRole('radiogroup', { name: 'Starts' });
    await expect(editStarts.getByRole('radio', { name: 'Workflow' })).toHaveAttribute('aria-checked', 'true');
    await expect(editStarts.getByRole('radio', { name: 'Workflow' })).toBeDisabled();
    await expect(edit.getByRole('combobox', { name: 'Workflow' })).toHaveValue('e2e-targeted');
    // Review 10-R11 A3: a stored schedule keeps what it starts: the Workflow field offers only its own
    // workflow, as the Agent field of an agent schedule offers only its own agent.
    await expect(edit.getByRole('combobox', { name: 'Workflow' }).locator('option')).toHaveCount(1);
    await expect(edit.getByRole('combobox', { name: 'Workflow' }).locator('option')).toHaveAttribute('value', 'e2e-targeted');
    await expect(edit.getByRole('textbox', { name: 'Input' })).toHaveValue('nightly release');
    // Review 10-R12 S1: a save cannot switch a stored schedule between an agent and a workflow, and a
    // duplicate is stored too, so the hint names only a new schedule.
    await expect(edit.getByText('A stored schedule keeps what it starts. Make a new schedule to start something else.')).toBeVisible();
    await page.screenshot({ path: path.join(SHOTS, 'schedule-workflow-target-1280.jpg'), fullPage: true, type: 'jpeg', quality: 70 });
    await edit.getByRole('button', { name: 'Close' }).click();

    // An event schedule that starts the workflow: the event detail names the workflow and its run.
    fs.writeFileSync(path.join(ALPHA_DIR, 'e2e-wf-on-event.json'), JSON.stringify({ id: 'e2e-wf-on-event', workflow: 'e2e-targeted', trigger: { kind: 'event', eventType: 'custom.e2e-wf' }, timezone: 'UTC', overlap: 'parallel', maxConcurrent: 5, missed: 'skip', prompt: 'on e2e-wf' }));
    ax('schedule', 'create', path.join(ALPHA_DIR, 'e2e-wf-on-event.json'), '--create');
    ax('schedule', 'resume', 'e2e-wf-on-event');
    const event = JSON.parse(ax('event', 'emit', 'custom.e2e-wf', '--source', 'e2e-ci', '--json')) as { id: string };
    await expect.poll(() => (JSON.parse(ax('event', 'list', '--type', 'custom.e2e-wf', '--json')) as { id: string; outcomeSummary: string }[]).find((e) => e.id === event.id)?.outcomeSummary ?? '', { timeout: 60_000 }).toBe('1 schedule: 1 started');
    await page.goto('/#/agents/events');
    await page.getByRole('button', { name: `Open event custom.e2e-wf ${event.id.slice(0, 8)}` }).click();
    const listening = page.getByRole('dialog').getByRole('region', { name: 'Listening schedules' });
    const line = listening.locator('[data-schedule="e2e-wf-on-event"]');
    await expect(line).toContainText('(workflow e2e-targeted)');
    await expect(line.getByRole('link', { name: /^workflow run .+ of e2e-targeted$/ })).toHaveAttribute('href', /^#\/agents\/workflows\/run%3A[0-9a-f]+$/);
    await axeClean(page, 'event detail of a workflow schedule');
    await page.keyboard.press('Escape');

    // The designer names what starts the workflow: kind, words, active or paused.
    await page.goto('/#/agents/workflows');
    await page.getByRole('button', { name: 'Edit e2e-targeted' }).click();
    const triggers = page.getByRole('region', { name: 'What starts e2e-targeted' });
    await expect(triggers.locator('[data-trigger]')).toHaveCount(2);
    await expect(triggers.locator('[data-trigger="e2e-wf-nightly"]')).toContainText('cron');
    await expect(triggers.locator('[data-trigger="e2e-wf-nightly"]')).toContainText('paused');
    await expect(triggers.locator('[data-trigger="e2e-wf-on-event"]')).toContainText('event');
    await expect(triggers.locator('[data-trigger="e2e-wf-on-event"]')).toContainText('custom.e2e-wf');
    await expect(triggers.locator('[data-trigger="e2e-wf-on-event"]')).toContainText('active');
    await axeClean(page, 'designer with trigger badges');
    await page.screenshot({ path: path.join(SHOTS, 'designer-triggers-1280.jpg'), fullPage: true, type: 'jpeg', quality: 70 });
    await page.getByRole('button', { name: 'Close', exact: true }).click();

    // A workflow nothing starts says so; a refused schedules read is said, never as "no triggers".
    await page.getByRole('button', { name: 'Edit e2e-needs-input' }).click();
    await expect(page.getByRole('region', { name: 'What starts e2e-needs-input' })).toContainText('No schedule or event starts this workflow.');
    await page.getByRole('button', { name: 'Close', exact: true }).click();
    await page.route(TOOL, async (route) => {
      const args = route.request().postDataJSON() as { arguments?: { action?: string }; action?: string };
      if ((args.arguments?.action ?? args.action) === 'schedules') return route.fulfill({ json: { isError: true, text: 'schedules read refused by the e2e story', structuredContent: null } });
      return route.continue();
    });
    await page.reload();
    await page.getByRole('button', { name: 'Edit e2e-targeted' }).click();
    const failed = page.getByRole('region', { name: 'What starts e2e-targeted' });
    await expect(failed.getByRole('alert')).toContainText('schedules read refused by the e2e story');
    await expect(failed).not.toContainText('No schedule or event starts this workflow.');
    // Either the last list read, said to be that, or no list at all with why: never an empty one.
    await expect(failed.getByRole('alert')).toContainText(/This is the last list read|what starts e2e-targeted is not known/);
    await axeClean(page, 'designer with a refused schedules read');
    await page.unroute(TOOL);
  } finally {
    const run = (() => { try { return scheduleShown('e2e-wf-on-event').lastFire?.runId ?? null; } catch { return null; } })();
    if (run) { try { ax('workflow', 'cancel', run); } catch { /* already ended */ } }
    for (const id of TARGET_SCHEDULES) dropScheduleIfThere(id);
  }
});

/** The designer's view transform: translate x, y and scale k. */
async function viewOf(page: Page): Promise<{ x: number; y: number; k: number }> {
  const transform = await canvas(page).locator('.wf-viewport').getAttribute('transform');
  const m = /translate\(([-\d.e]+),([-\d.e]+)\) scale\(([-\d.e]+)\)/.exec(transform ?? '');
  if (!m) throw new Error(`no view transform in ${transform}`);
  return { x: Number(m[1]), y: Number(m[2]), k: Number(m[3]) };
}

test('10-01 zoom and pan: the buttons, the keys, the wheel and a background drag change the view; Fit restores it', async ({ page }) => {
  test.setTimeout(120_000);
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  await page.goto('/#/agents/workflows');
  await page.getByRole('button', { name: 'Edit e2e-release' }).click();
  await expect(nodeOn(page, 'write')).toBeVisible();
  // The fitted view once the canvas has its width.
  await expect(async () => {
    const first = await viewOf(page);
    await page.waitForTimeout(250);
    expect(await viewOf(page)).toEqual(first);
  }).toPass({ timeout: 10_000 });
  const fitted = await viewOf(page);
  const tools = page.getByRole('toolbar', { name: 'Designer tools' });

  // The buttons: in scales up around the centre, out scales down.
  await tools.getByRole('button', { name: /^Zoom in/ }).click();
  await expect.poll(async () => (await viewOf(page)).k).toBeCloseTo(fitted.k * 1.25, 5);
  await tools.getByRole('button', { name: /^Zoom out/ }).click();
  await tools.getByRole('button', { name: /^Zoom out/ }).click();
  await expect.poll(async () => (await viewOf(page)).k).toBeCloseTo(fitted.k * 1.25 * 0.8 * 0.8, 5);
  await tools.getByRole('button', { name: /^Fit/ }).click();
  await expect.poll(() => viewOf(page)).toEqual(fitted);

  // The keys, with a node focused: + and - zoom, 0 fits.
  await nodeOn(page, 'write').focus();
  await page.keyboard.press('+');
  await expect.poll(async () => (await viewOf(page)).k).toBeGreaterThan(fitted.k);
  await page.keyboard.press('0');
  await expect.poll(() => viewOf(page)).toEqual(fitted);
  await page.keyboard.press('-');
  await expect.poll(async () => (await viewOf(page)).k).toBeLessThan(fitted.k);
  await page.keyboard.press('0');
  await expect.poll(() => viewOf(page)).toEqual(fitted);

  // The wheel zooms around the pointer, and the page does not scroll.
  const box = (await canvas(page).boundingBox())!;
  const scrolled = await page.evaluate(() => window.scrollY);
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.wheel(0, -400);
  await expect.poll(async () => (await viewOf(page)).k).toBeGreaterThan(fitted.k);
  const zoomedIn = await viewOf(page);
  expect(await page.evaluate(() => window.scrollY)).toBe(scrolled);
  await page.mouse.wheel(0, 800);
  await expect.poll(async () => (await viewOf(page)).k).toBeLessThan(zoomedIn.k);

  // A drag on the background pans by the distance dragged; the scale stays.
  const before = await viewOf(page);
  await dragBetween(page, { x: box.x + 8, y: box.y + 8 }, { x: box.x + 128, y: box.y + 68 });
  await expect.poll(async () => (await viewOf(page)).x).toBeCloseTo(before.x + 120, 0);
  const panned = await viewOf(page);
  expect(panned.y).toBeCloseTo(before.y + 60, 0);
  expect(panned.k).toBeCloseTo(before.k, 5);
  // Nothing was selected or moved by the pan: the stored layout is as it was.
  await expect(status(page)).not.toContainText('Moved');

  await axeClean(page, 'designer zoomed and panned');
  await tools.getByRole('button', { name: /^Fit/ }).click();
  await expect.poll(() => viewOf(page)).toEqual(fitted);
});

// ---------------------------------------------------------------------------------------------
// Review 10-R8: a workflow schedule's History is read by its id on the server (F1), "Started by"
// says the truthful status (F2), and run links open what they name (F3).

const R8_FLOW = 'e2e-r8-flow';
const R8_SCHEDULES = ['e2e-r8-rare', 'e2e-r8-often', 'e2e-r8-refused', 'e2e-r8-finished', 'e2e-r8-gone'];

function storeSchedule(body: Record<string, unknown>, resume = true) {
  const id = String(body.id);
  const file = path.join(ALPHA_DIR, `${id}.json`);
  fs.writeFileSync(file, JSON.stringify({ timezone: 'UTC', overlap: 'parallel', maxConcurrent: 5, missed: 'skip', prompt: 'r8', workflow: R8_FLOW, ...body }));
  ax('schedule', 'create', file, '--create');
  if (resume) ax('schedule', 'resume', id);
}

test('10-R8: a workflow schedule\'s History is read by its id, Started by is truthful, and run links open what they name', async ({ page }) => {
  test.setTimeout(240_000);
  for (const id of R8_SCHEDULES) dropScheduleIfThere(id);
  storeWorkflow({ id: R8_FLOW, name: 'E2E round 8', nodes: [{ id: 'ask', kind: 'approval' }] });
  const started: string[] = [];
  // The server writes to the same store while this story runs: wait for its
  // write lock instead of failing with "database is locked".
  const db = () => openAxDb(ALPHA_DIR);
  try {
    await page.setViewportSize({ width: 1280, height: 1000 });
    await connect(page);
    storeSchedule({ id: 'e2e-r8-rare', trigger: { kind: 'manual' } });
    storeSchedule({ id: 'e2e-r8-often', trigger: { kind: 'manual' } });
    storeSchedule({ id: 'e2e-r8-refused', trigger: { kind: 'manual' } });
    // A cron whose next time falls after its end: no fire time left, finished.
    storeSchedule({ id: 'e2e-r8-finished', trigger: { kind: 'cron', expression: '0 3 29 2 *' }, endAt: Date.now() + 86_400_000 });

    // F2: with the kill switch on, a fire is refused and the schedules do not run; "Started by" says so.
    ax('run', 'kill-switch', 'on');
    try { ax('schedule', 'trigger', 'e2e-r8-refused'); } catch { /* refused: the kill switch is on */ }
    await page.goto('/#/agents/workflows');
    await page.getByRole('button', { name: `Edit ${R8_FLOW}` }).click();
    let triggers = page.getByRole('region', { name: `What starts ${R8_FLOW}` });
    await expect(triggers.locator('[data-trigger="e2e-r8-rare"]')).toContainText('not running: kill switch', { timeout: 20_000 });
    await expect(triggers).not.toContainText(/\bactive\b/);
    await page.getByRole('button', { name: 'Close', exact: true }).click();
    ax('run', 'kill-switch', 'off');

    // With it off: the refused schedule is Not firing with the server's sentence, the cron is finished
    // with why, and only the schedules that fire read active.
    await page.reload();
    await page.getByRole('button', { name: `Edit ${R8_FLOW}` }).click();
    triggers = page.getByRole('region', { name: `What starts ${R8_FLOW}` });
    const refusedLine = triggers.locator('[data-trigger="e2e-r8-refused"]');
    await expect(refusedLine).toContainText('Not firing', { timeout: 20_000 });
    await expect(refusedLine.locator('[data-field="trigger-why"]')).toContainText('kill switch');
    await expect(refusedLine).not.toContainText(/\bactive\b/);
    const finishedLine = triggers.locator('[data-trigger="e2e-r8-finished"]');
    await expect(finishedLine).toContainText('finished');
    await expect(finishedLine.locator('[data-field="trigger-why"]')).toContainText('No fire time left');
    await expect(triggers.locator('[data-trigger="e2e-r8-rare"]')).toContainText('active');
    await axeClean(page, 'designer with truthful trigger statuses');
    await page.screenshot({ path: path.join(SHOTS, 'designer-triggers-truthful-1280.jpg'), fullPage: true, type: 'jpeg', quality: 70 });
    await page.getByRole('button', { name: 'Close', exact: true }).click();

    // F1: the rare schedule starts one run; the often one has 101 newer runs of the same workflow.
    const rare = (JSON.parse(ax('schedule', 'trigger', 'e2e-r8-rare', '--json')) as { id: string }).id;
    started.push(rare);
    const store = db();
    try {
      const insert = store.prepare(`INSERT INTO orch_workflow_runs (id, workflow_id, workflow_version, body, state, schedule_id, trigger_kind, created_at, ended_at)
        VALUES (?, ?, 1, '{"id":"${R8_FLOW}","nodes":[{"id":"ask","kind":"approval"}]}', 'completed', 'e2e-r8-often', 'manual', ?, ?)`);
      const now = Date.now();
      store.exec('BEGIN IMMEDIATE');
      try {
        for (let i = 0; i < 101; i += 1) insert.run(`e2e-r8-often-${String(i).padStart(3, '0')}`, R8_FLOW, now + 1_000 + i, now + 1_000 + i);
        store.exec('COMMIT');
      } catch (error) {
        store.exec('ROLLBACK');
        throw error;
      }
    } finally {
      store.close();
    }
    await page.goto('/#/agents/schedules');
    const row = schedulesRow(page, 'e2e-r8-rare');
    // The workflow link opens that workflow in the designer.
    await expect(row.getByRole('link', { name: `Open workflow ${R8_FLOW} in the designer` })).toHaveAttribute('href', `#/agents/workflows/${encodeURIComponent(`workflow:${R8_FLOW}`)}`);
    await row.getByRole('button', { name: 'Open e2e-r8-rare' }).click();
    const drawer = page.getByRole('dialog', { name: 'e2e-r8-rare' });
    const history = drawer.getByRole('region', { name: 'History of e2e-r8-rare' });
    const runLink = history.getByRole('link', { name: `workflow run ${rare.slice(0, 8)} of ${R8_FLOW}` });
    await expect(runLink).toBeVisible({ timeout: 20_000 });
    await expect(history).not.toContainText('This schedule has started no workflow run yet.');
    await expect(runLink).toHaveAttribute('href', `#/agents/workflows/${encodeURIComponent(`run:${rare}`)}`);
    await axeClean(page, 'history of a workflow schedule');

    // F3a: the run link opens that run on its graph, though it is not among the newest 30.
    await runLink.click();
    const runDrawer = page.getByRole('dialog', { name: `Workflow run ${rare.slice(0, 8)}` });
    await expect(runDrawer.getByRole('group', { name: 'Workflow run canvas' })).toBeVisible({ timeout: 20_000 });
    await expect(runDrawer.locator('[data-node-id="ask"]')).toBeVisible();
    await axeClean(page, 'workflow run opened from its link');
    await page.keyboard.press('Escape');
    await expect(runDrawer).toHaveCount(0);
    // A run that is not there says so, never an empty drawer.
    await page.goto(`/#/agents/workflows/${encodeURIComponent('run:e2e-r8-missing')}`);
    const missing = page.getByRole('dialog', { name: 'Workflow run e2e-r8-m' });
    await expect(missing.getByRole('alert')).toContainText('e2e-r8-missing', { timeout: 20_000 });
    await page.keyboard.press('Escape');

    // The workflow link opens the designer on that workflow.
    await page.goto('/#/agents/schedules');
    await schedulesRow(page, 'e2e-r8-rare').getByRole('link', { name: `Open workflow ${R8_FLOW} in the designer` }).click();
    await expect(page.getByRole('region', { name: `What starts ${R8_FLOW}` })).toBeVisible({ timeout: 20_000 });
    await page.getByRole('button', { name: 'Close', exact: true }).click();

    // F3b: an event row whose workflow schedule was deleted still names its run. Since 10-R11 S3 the
    // server reads the workflow from the workflow run itself, so the run is linked as a workflow run.
    storeSchedule({ id: 'e2e-r8-gone', trigger: { kind: 'event', eventType: 'custom.e2e-r8' } });
    const event = JSON.parse(ax('event', 'emit', 'custom.e2e-r8', '--source', 'e2e-ci', '--json')) as { id: string };
    await expect.poll(() => (JSON.parse(ax('event', 'list', '--type', 'custom.e2e-r8', '--json')) as { id: string; outcomeSummary: string }[]).find((e) => e.id === event.id)?.outcomeSummary ?? '', { timeout: 60_000 }).toBe('1 schedule: 1 started');
    const gone = scheduleShown('e2e-r8-gone').lastFire?.runId ?? '';
    expect(gone).not.toBe('');
    started.push(gone);
    ax('schedule', 'delete', 'e2e-r8-gone');
    await page.goto('/#/agents/events');
    await page.getByRole('button', { name: `Open event custom.e2e-r8 ${event.id.slice(0, 8)}` }).click();
    const line = page.getByRole('dialog').getByRole('region', { name: 'Listening schedules' }).locator('[data-schedule="e2e-r8-gone"]');
    await expect(line).toContainText(`(workflow ${R8_FLOW})`);
    await expect(line.locator('[data-field="unlinked-run"]')).toHaveCount(0);
    await expect(line.getByRole('link', { name: new RegExp(`^workflow run ${gone.slice(0, 8)}.* of ${R8_FLOW}$`) })).toHaveAttribute('href', `#/agents/workflows/${encodeURIComponent(`run:${gone}`)}`);
    await axeClean(page, 'event detail of a deleted workflow schedule');
    await page.keyboard.press('Escape');
  } finally {
    try { ax('run', 'kill-switch', 'off'); } catch { /* already off */ }
    for (const run of started) { try { ax('workflow', 'cancel', run); } catch { /* already ended */ } }
    const store = db();
    try { store.prepare("DELETE FROM orch_workflow_runs WHERE id LIKE 'e2e-r8-often-%'").run(); } finally { store.close(); }
    for (const id of R8_SCHEDULES) dropScheduleIfThere(id);
  }
});

// Review 10-R9 A2: the workflow-run drawer shows the run its address names. A Cancel question opened
// on one run closes when the address switches to another run (by Back or by an edit of the address),
// so it can never confirm on the other run.
test('10-R9 A2: a Cancel question opened on one run closes when the address switches runs, and the other run is not cancelled', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'e2e-r9-switch', name: 'E2E r9 switch', nodes: [{ id: 'gate', kind: 'approval' }] });
  const runA = startRun('e2e-r9-switch');
  const runB = startRun('e2e-r9-switch');
  const address = (run: string) => `/#/agents/workflows/${encodeURIComponent(`run:${run}`)}`;
  const drawerOf = (run: string) => page.getByRole('dialog', { name: `Workflow run ${run.slice(0, 8)}` });
  const ask = page.getByRole('dialog', { name: 'Cancel this run of e2e-r9-switch?' });
  try {
    await page.setViewportSize({ width: 1280, height: 1000 });
    await connect(page);
    // Run B, then run A, by address.
    await page.goto(address(runB));
    await expect(drawerOf(runB).locator('[data-node-id="gate"]')).toHaveAttribute('data-state', 'approval-required', { timeout: 30_000 });
    await page.goto(address(runA));
    await expect(drawerOf(runA).locator('[data-node-id="gate"]')).toHaveAttribute('data-state', 'approval-required', { timeout: 30_000 });

    // The Cancel question on A; Back to B closes it.
    await drawerOf(runA).getByRole('button', { name: 'Cancel run' }).click();
    await expect(ask).toBeVisible();
    await page.goBack();
    await expect(drawerOf(runB).locator('[data-node-id="gate"]')).toHaveAttribute('data-state', 'approval-required', { timeout: 30_000 });
    await expect(ask).toHaveCount(0);

    // The Cancel question on A again; an edit of the address to B closes it too.
    await page.goto(address(runA));
    await expect(drawerOf(runA).locator('[data-node-id="gate"]')).toHaveAttribute('data-state', 'approval-required', { timeout: 30_000 });
    await drawerOf(runA).getByRole('button', { name: 'Cancel run' }).click();
    await expect(ask).toBeVisible();
    await page.goto(address(runB));
    await expect(drawerOf(runB).locator('[data-node-id="gate"]')).toHaveAttribute('data-state', 'approval-required', { timeout: 30_000 });
    await expect(ask).toHaveCount(0);
    await axeClean(page, 'workflow run drawer after the address switched runs');

    // Neither run was cancelled.
    expect(runStatus(runA).state).not.toBe('cancelled');
    expect(runStatus(runB).state).not.toBe('cancelled');
    expect(audited('workflow.cancel', runA)).toBe(0);
    expect(audited('workflow.cancel', runB)).toBe(0);
  } finally {
    for (const run of [runA, runB]) { try { ax('workflow', 'cancel', run); } catch { /* already ended */ } }
  }
});

// Review round 10 of SPEC-10, A1: a poll that fails once keeps the last good read on screen, with
// an alert that says so; the open Reject question and its typed reason stay, and the next poll recovers.
test('10-R10 A1: a failed poll of the run or of the runs list keeps the run view, the open Reject question and its typed reason', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'e2e-r10-keep', name: 'E2E r10 keep', nodes: [{ id: 'gate', kind: 'approval' }] });
  const id = startRun('e2e-r10-keep');
  const staleRun = page.locator('[data-field="stale-read"]').filter({ hasText: 'The workflow run could not be read again' });
  const staleRuns = page.locator('[data-field="stale-read"]').filter({ hasText: 'The workflow runs could not be read again' });
  try {
    await page.setViewportSize({ width: 1280, height: 1000 });
    await connect(page);
    await openRun(page, 'e2e-r10-keep', id);
    await expectState(page, 'gate', 'approval-required', 'Approval required');
    await runNode(page, 'gate').click();
    await page.keyboard.press('r');
    const reject = page.getByRole('dialog', { name: 'Reject gate?' });
    const reason = reject.getByRole('textbox');
    await reason.fill('typed before the poll failed');

    // One poll of the run gets no answer: the run, the question and the reason stay, and an alert says why.
    let runFailed = 0;
    let runsFailed = 0;
    let failRuns = false;
    await page.route(TOOL, async (route) => {
      const body = route.request().postData() ?? '';
      if (body.includes('"workflowRun"') && runFailed === 0) {
        runFailed += 1;
        await route.abort('failed');
        return;
      }
      if (failRuns && body.includes('"workflowRuns"') && runsFailed === 0) {
        runsFailed += 1;
        await route.fulfill({ json: { text: 'orchestration: e2e refusal of workflowRuns', structuredContent: null, isError: true } });
        return;
      }
      await route.continue();
    });
    await expect(staleRun).toBeVisible({ timeout: 15_000 });
    await expect(staleRun).toHaveAttribute('role', 'alert');
    await expect(staleRun).toContainText('This is the last read, from');
    expect(runFailed).toBe(1);
    await expect(reject).toBeVisible();
    await expect(reason).toHaveValue('typed before the poll failed');
    await expect(runNode(page, 'gate')).toHaveAttribute('data-state', 'approval-required');
    await page.screenshot({ path: path.join(SHOTS, '10-R10-run-kept.jpg'), type: 'jpeg', quality: 70 });
    // The next poll recovers: the alert goes, the question and the reason stay.
    await expect(staleRun).toHaveCount(0, { timeout: 15_000 });
    await expect(reject).toBeVisible();
    await expect(reason).toHaveValue('typed before the poll failed');

    // One poll of the runs list is refused: the list, the drawer and the question stay.
    failRuns = true;
    await expect(staleRuns).toBeVisible({ timeout: 15_000 });
    await expect(staleRuns).toHaveAttribute('role', 'alert');
    await expect(staleRuns).toContainText('e2e refusal of workflowRuns');
    expect(runsFailed).toBe(1);
    await expect(reject).toBeVisible();
    await expect(reason).toHaveValue('typed before the poll failed');
    await expect(staleRuns).toHaveCount(0, { timeout: 15_000 });
    await expect(reject).toBeVisible();
    await expect(reason).toHaveValue('typed before the poll failed');
    await page.unroute(TOOL);

    // The question still works: Reject sends the typed reason.
    await reject.getByRole('button', { name: 'Reject', exact: true }).click();
    await expect(reject).toHaveCount(0, { timeout: 15_000 });
    await serverSays(() => {
      const run = runStatus(id);
      expect(nodeOf(run, 'gate').state).toBe('failed');
      expect(nodeOf(run, 'gate').message).toContain('typed before the poll failed');
    });
  } finally {
    try { ax('workflow', 'cancel', id); } catch { /* already ended */ }
  }
});

// Review round 11 of SPEC-10, A1: a result restored after a reload has no known time, so it is never
// kept as the last read. When the first read after the reload fails, the run view shows the error and
// Try again (guide: "a first read that fails shows the failure"), not the old run under a stale alert.
test('10-R11 A1: after a reload, a failed first read of the run shows the error and Try again, not the old run', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'e2e-r11-reload', name: 'E2E r11 reload', nodes: [{ id: 'gate', kind: 'approval' }] });
  const id = startRun('e2e-r11-reload');
  const stale = page.locator('[data-field="stale-read"]');
  const failed = page.locator('.orch-error').filter({ hasText: 'could not be reached for the workflow run' });
  try {
    await page.setViewportSize({ width: 1280, height: 1000 });
    await connect(page);
    // The run by its address, so a reload opens it again.
    await page.goto(`/#/agents/workflows/${encodeURIComponent(`run:${id}`)}`);
    await expectState(page, 'gate', 'approval-required', 'Approval required');
    // The read is in the saved snapshot; every read of the run after the reload gets no answer.
    let aborted = 0;
    await page.route(TOOL, async (route) => {
      if ((route.request().postData() ?? '').includes('"workflowRun"')) {
        aborted += 1;
        await route.abort('failed');
        return;
      }
      await route.continue();
    });
    await page.reload();
    await expect(failed).toBeVisible({ timeout: 20_000 });
    await expect(failed).toHaveAttribute('role', 'alert');
    await expect(failed.getByRole('button', { name: 'Try again' })).toBeVisible();
    expect(aborted).toBeGreaterThan(0);
    await expect(stale).toHaveCount(0);
    await expect(runCanvas(page)).toHaveCount(0);
    await axeClean(page, 'workflow run that could not be read after a reload');

    // With the server reachable again, Try again reads the run.
    await page.unroute(TOOL);
    await failed.getByRole('button', { name: 'Try again' }).click();
    await expectState(page, 'gate', 'approval-required', 'Approval required');
    await expect(failed).toHaveCount(0);
  } finally {
    try { ax('workflow', 'cancel', id); } catch { /* already ended */ }
  }
});

// Review round 11 of SPEC-10, A2: removing the focused item, by key or by the panel's Remove button,
// moves focus to what remains (a node, or the "Graph as a list" heading when no node is left), so
// the designer's keys keep working; a rename with Enter keeps focus on the renamed node's Node id field.
test('10-R11 A2: Delete, Remove node and Remove connection keep focus in the designer, and a rename keeps it on Node id', async ({ page }) => {
  test.setTimeout(120_000);
  await newWorkflow(page);
  const tools = page.getByRole('toolbar', { name: 'Designer tools' });
  for (let i = 0; i < 3; i += 1) await tools.getByRole('button', { name: /^Wait/ }).click();
  const ids = async () => (await definition(page)).nodes.map((n) => n.id);
  expect(await ids()).toEqual(['wait-1', 'wait-2', 'wait-3']);

  // Delete on a focused node: focus goes to the next node, and A then adds a node.
  await nodeOn(page, 'wait-1').focus();
  await page.keyboard.press('Enter');
  await page.keyboard.press('Delete');
  await expect(status(page)).toHaveText('Removed node wait-1.');
  await expect(nodeOn(page, 'wait-2')).toBeFocused();
  await page.keyboard.press('a');
  await expect(status(page)).toHaveText('Added agent node agent-1.');
  expect(await ids()).toEqual(['wait-2', 'wait-3', 'agent-1']);

  // Backspace on a focused connection: focus goes to the node that needed it.
  await nodeOn(page, 'wait-2').focus();
  await page.keyboard.press('Enter');
  await page.keyboard.press('c');
  await nodeOn(page, 'wait-3').focus();
  await page.keyboard.press('Enter');
  await expect(status(page)).toHaveText('Connected: wait-3 needs wait-2.');
  const edge = page.locator('[data-edge="wait-2→wait-3"]');
  await edge.focus();
  await page.keyboard.press('Enter');
  await page.keyboard.press('Backspace');
  await expect(status(page)).toHaveText('Removed the connection from wait-2 to wait-3.');
  await expect(edge).toHaveCount(0);
  await expect(nodeOn(page, 'wait-3')).toBeFocused();
  await page.keyboard.press('p');
  await expect(status(page)).toHaveText('Added approval node approval-1.');

  // The panel's Remove connection and Remove node move focus the same way.
  await nodeOn(page, 'wait-2').focus();
  await page.keyboard.press('Enter');
  await page.keyboard.press('c');
  await nodeOn(page, 'wait-3').focus();
  await page.keyboard.press('Enter');
  await panel(page).getByRole('button', { name: 'Remove connection' }).click();
  await expect(nodeOn(page, 'wait-3')).toBeFocused();
  await page.keyboard.press('w');
  await expect(status(page)).toHaveText(/^Added wait node wait-\d+\.$/);
  await nodeOn(page, 'agent-1').click();
  await panel(page).getByRole('button', { name: 'Remove node' }).click();
  await expect(status(page)).toHaveText('Removed node agent-1.');
  await expect(page.locator('.wf-designer [data-node-id]:focus')).toHaveCount(1);
  await page.keyboard.press('a');
  await expect(status(page)).toHaveText('Added agent node agent-1.');

  // A rename with Enter keeps focus on the renamed node's Node id field.
  await nodeOn(page, 'wait-2').click();
  const id = panel(page).getByRole('textbox', { name: 'Node id' });
  await id.fill('pause');
  await id.press('Enter');
  await expect(status(page)).toHaveText('Renamed wait-2 to pause.');
  await expect(panel(page).getByRole('heading', { name: /Node pause/ })).toBeVisible();
  await expect(id).toBeFocused();
  await expect(id).toHaveValue('pause');

  // With every node removed, focus goes to the "Graph as a list" heading and the keys still work.
  for (const left of await ids()) {
    await nodeOn(page, left).click();
    await page.keyboard.press('Delete');
  }
  await expect(page.locator('.wf-designer [data-node-id]')).toHaveCount(0);
  await expect(page.getByRole('heading', { name: 'Graph as a list' })).toBeFocused();
  await page.keyboard.press('w');
  await expect(status(page)).toHaveText(/^Added wait node wait-\d+\.$/);
  await axeClean(page, 'designer after removals');
});

test('10-R12 A1, A2, A3: a panel change from inside the panel keeps focus in the designer; the Input hint names Check and preview', async ({ page }) => {
  test.setTimeout(120_000);
  await newWorkflow(page);
  const tools = page.getByRole('toolbar', { name: 'Designer tools' });
  for (let i = 0; i < 2; i += 1) await tools.getByRole('button', { name: /^Wait/ }).click();
  const focusedInPanel = page.locator('.wf-panel :focus');

  // A1: Tab out of a renamed Node id: the rename is applied, and focus is on the field Tab moved to.
  await nodeOn(page, 'wait-1').click();
  const id = panel(page).getByRole('textbox', { name: 'Node id' });
  await id.fill('pause');
  await id.press('Tab');
  await expect(status(page)).toHaveText('Renamed wait-1 to pause.');
  await expect(panel(page).getByRole('heading', { name: /Node pause/ })).toBeVisible();
  await expect(panel(page).getByRole('textbox', { name: 'Wait (seconds)' })).toBeFocused();
  // Tab goes on in the new panel, and Shift+Tab goes back to the renamed id.
  await page.keyboard.press('Shift+Tab');
  await expect(id).toBeFocused();
  await expect(id).toHaveValue('pause');
  await page.keyboard.press('Tab');
  await page.keyboard.press('Tab');
  const need = panel(page).getByRole('combobox', { name: 'Add a need' });
  await expect(need).toBeFocused();

  // A2: Add need selects the new connection: focus is in the connection's panel, and the keys work.
  await need.selectOption('wait-2');
  await page.keyboard.press('Tab');
  await expect(panel(page).getByRole('button', { name: 'Add need' })).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(status(page)).toHaveText('Connected: pause needs wait-2.');
  await expect(panel(page).getByRole('heading', { name: 'Connection wait-2 to pause' })).toBeVisible();
  await expect(focusedInPanel).toHaveCount(1);
  await page.keyboard.press('Escape');
  await expect(page.locator('[data-edge="wait-2→pause"]')).toBeFocused();

  // A2: a Needs item selects its connection: focus is in the connection's panel, and Delete removes it.
  await nodeOn(page, 'pause').click();
  await panel(page).getByRole('button', { name: 'wait-2' }).focus();
  await page.keyboard.press('Enter');
  await expect(panel(page).getByRole('heading', { name: 'Connection wait-2 to pause' })).toBeVisible();
  await expect(focusedInPanel).toHaveCount(1);
  await page.keyboard.press('Delete');
  await expect(status(page)).toHaveText('Removed the connection from wait-2 to pause.');
  await expect(nodeOn(page, 'pause')).toBeFocused();

  // A2: Escape on a panel button clears the selection and focus goes to the node, where the keys work.
  await nodeOn(page, 'pause').click();
  await panel(page).getByRole('button', { name: 'Remove node' }).focus();
  await page.keyboard.press('Escape');
  await expect(panel(page).getByRole('heading', { name: 'Workflow' })).toBeVisible();
  await expect(nodeOn(page, 'pause')).toBeFocused();
  await page.keyboard.press('w');
  await expect(status(page)).toHaveText(/^Added wait node wait-\d+\.$/);
  await axeClean(page, 'designer after panel changes');

  // A3: the Input hint of a workflow schedule says that Check and preview refuses a required input.
  await page.goto('/#/agents/schedules');
  await page.getByRole('button', { name: 'New schedule' }).click();
  const editor = page.getByRole('dialog', { name: 'New schedule' });
  await editor.getByRole('radiogroup', { name: 'Starts' }).getByRole('radio', { name: 'Workflow' }).click();
  await expect(editor.getByText('A workflow input that is required and has no default cannot be given here: Check and preview says so, and Save stays held.')).toBeVisible();
  await expect(editor.getByText('Save says so.')).toHaveCount(0);
});

test('10-R14 A1: a rename applied by a click on page text leaves focus where the click put it', async ({ page }) => {
  test.setTimeout(120_000);
  await newWorkflow(page);
  const tools = page.getByRole('toolbar', { name: 'Designer tools' });
  await tools.getByRole('button', { name: /^Wait/ }).click();
  await nodeOn(page, 'wait-1').click();
  const id = panel(page).getByRole('textbox', { name: 'Node id' });
  await id.fill('pause');
  // Plain text that takes no focus, outside the designer: the blade's subtitle (the page behind the blade
  // takes no clicks).
  const heading = page.getByRole('dialog', { name: 'New workflow' }).getByText(/^Add nodes/);
  const box = (await heading.boundingBox())!;
  const hit = await page.evaluate(({ x, y }) => {
    const el = document.elementFromPoint(x, y);
    return el ? el.closest('a, button, input, select, textarea, [tabindex]:not([role="dialog"])') === null : false;
  }, { x: box.x + 4, y: box.y + box.height / 2 });
  expect(hit, 'the point is plain text').toBe(true);
  await page.mouse.click(box.x + 4, box.y + box.height / 2);
  await expect(status(page)).toHaveText('Renamed wait-1 to pause.');
  await expect(panel(page).getByRole('heading', { name: /Node pause/ })).toBeVisible();
  await expect(page.locator('.wf-panel :focus')).toHaveCount(0);
  await expect(panel(page).getByRole('textbox', { name: 'Node id' })).not.toBeFocused();
  // Typing now does not change the node id.
  await page.keyboard.type('zz');
  await expect(panel(page).getByRole('textbox', { name: 'Node id' })).toHaveValue('pause');
});

test('10-R15 A1, A2, A3: a press that moves no focus keeps the designer keys; a click on a panel control works with a rename pending and where a click does not focus a button', async ({ page }) => {
  test.setTimeout(120_000);
  await newWorkflow(page);
  const tools = page.getByRole('toolbar', { name: 'Designer tools' });
  for (let i = 0; i < 3; i += 1) await tools.getByRole('button', { name: /^Wait/ }).click();
  const focusedInPanel = page.locator('.wf-panel :focus');

  // A1: a drag from a port (which moves no focus) while a panel field has focus: the new connection's
  // panel takes focus, and Delete removes the connection.
  await nodeOn(page, 'wait-1').click();
  await panel(page).getByRole('textbox', { name: 'Wait (seconds)' }).fill('30');
  await dragBetween(page, await centre(page.locator('[data-port="wait-1"]')), await centre(nodeOn(page, 'wait-2').locator('.wf-node-box')));
  await expect(status(page)).toHaveText('Connected: wait-2 needs wait-1.');
  await expect(panel(page).getByRole('heading', { name: 'Connection wait-1 to wait-2' })).toBeVisible();
  await expect(focusedInPanel).toHaveCount(1);
  await page.keyboard.press('Delete');
  await expect(status(page)).toHaveText('Removed the connection from wait-1 to wait-2.');

  // A3: with a rename pending, a click on a panel button does what it says: the rename is applied
  // and the button acts, as the panel is not built again by the rename.
  await nodeOn(page, 'wait-3').click();
  await panel(page).getByRole('textbox', { name: 'Node id' }).fill('gone');
  await panel(page).getByRole('button', { name: 'Remove node' }).click();
  await expect(nodeOn(page, 'gone')).toHaveCount(0);
  await expect(nodeOn(page, 'wait-3')).toHaveCount(0);

  // A2: where a press on a button moves no focus (Safari, Firefox on macOS), emulated: a click on
  // Add need still leaves focus in the new connection's panel.
  await page.evaluate(() => document.addEventListener('mousedown', (event) => {
    if (event.target instanceof Element && event.target.closest('button')) {
      event.preventDefault();
      (document.activeElement as HTMLElement | null)?.blur();
    }
  }, true));
  await nodeOn(page, 'wait-2').click();
  await panel(page).getByRole('combobox', { name: 'Add a need' }).selectOption('wait-1');
  await panel(page).getByRole('button', { name: 'Add need' }).click();
  await expect(status(page)).toHaveText('Connected: wait-2 needs wait-1.');
  await expect(panel(page).getByRole('heading', { name: 'Connection wait-1 to wait-2' })).toBeVisible();
  await expect(focusedInPanel).toHaveCount(1);
  await page.keyboard.press('Delete');
  await expect(status(page)).toHaveText('Removed the connection from wait-1 to wait-2.');
});

test('10-R16 A1: a node added under a renamed node\'s old id gets its own panel, without the renamed node\'s draft', async ({ page }) => {
  test.setTimeout(120_000);
  await newWorkflow(page);
  const tools = page.getByRole('toolbar', { name: 'Designer tools' });
  await tools.getByRole('button', { name: /^Wait/ }).click();
  await nodeOn(page, 'wait-1').click();
  await panel(page).getByRole('textbox', { name: 'Wait (seconds)' }).fill('abc');
  const id = panel(page).getByRole('textbox', { name: 'Node id' });
  await id.fill('held');
  await id.press('Enter');
  await expect(status(page)).toHaveText('Renamed wait-1 to held.');
  // The renamed node keeps its panel and its draft.
  await expect(panel(page).getByRole('textbox', { name: 'Wait (seconds)' })).toHaveValue('abc');
  await tools.getByRole('button', { name: /^Wait/ }).click();
  await expect(nodeOn(page, 'wait-1')).toHaveCount(1);
  await nodeOn(page, 'wait-1').click();
  await expect(panel(page).getByRole('heading', { name: /Node wait-1/ })).toBeVisible();
  await expect(panel(page).getByRole('textbox', { name: 'Wait (seconds)' })).toHaveValue('60');
  await expect(page.getByText(/of wait-1 does not read/)).toHaveCount(0);
  // The renamed node again: its own stored value, in a panel of its own.
  await nodeOn(page, 'held').click();
  await expect(panel(page).getByRole('heading', { name: /Node held/ })).toBeVisible();
  await expect(panel(page).getByRole('textbox', { name: 'Wait (seconds)' })).toHaveValue('60');
});

test('10-R17 A1: the selected item of the graph list reads at AA contrast, also at 375px', async ({ page }) => {
  test.setTimeout(120_000);
  await newWorkflow(page);
  const tools = page.getByRole('toolbar', { name: 'Designer tools' });
  await tools.getByRole('button', { name: /^Agent/ }).click();
  await tools.getByRole('button', { name: /^Wait/ }).click();
  await nodeOn(page, 'agent-1').click();
  await expect(page.locator('.wf-list-item[aria-pressed="true"]')).toHaveCount(1);
  // Every text on the selected item, measured from the colours drawn: at least 4.5:1 (WCAG 1.4.3).
  await expect.poll(() => pressedItemContrast(page), { timeout: 5_000 }).not.toBeNull();
  expect(await pressedItemContrast(page), 'selected graph list item contrast').toBeGreaterThanOrEqual(4.5);
  for (const width of [375, 1280]) {
    await page.setViewportSize({ width, height: 1000 });
    await axeClean(page, `designer with a node selected at ${width}px`);
  }
});

test('10-R18 A1: the selected item of a run\'s node list reads at AA contrast, also with a dim state badge', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'e2e-contrast', name: 'E2E contrast', nodes: [
    { id: 'gate', kind: 'approval' },
    { id: 'after', kind: 'wait', secs: 5, needs: ['gate'] },
  ] });
  const id = startRun('e2e-contrast');
  await openRun(page, 'e2e-contrast', id);
  const list = page.locator('.wf-list').filter({ has: page.locator('#wf-run-list-title') });
  // A pending node: its state badge is in the dim tone.
  await list.getByRole('button', { name: /^after/ }).click();
  await expect(list.locator('.wf-list-item[aria-pressed="true"] .wf-tone--dim')).toHaveCount(1);
  await expect.poll(() => pressedItemContrast(page), { timeout: 5_000 }).not.toBeNull();
  expect(await pressedItemContrast(page), 'selected run node list item contrast').toBeGreaterThanOrEqual(4.5);
  await axeClean(page, 'run view with a pending node selected');
  await page.keyboard.press('Escape');
});

// Review round 20 of SPEC-10: a selected node and a focused node look different, in the designer and in a run;
// a pressed toggle shows it; a dialog gives the focus back to what opened it, also after a refused change.

/** The stroke of a node's box and of its focus ring, as the browser paints them. */
const nodeLook = (node: Locator) => node.evaluate((g) => {
  const box = g.querySelector('.wf-node-box');
  const ring = g.querySelector('.wf-focus-ring');
  return {
    box: box ? getComputedStyle(box).stroke : null,
    ring: ring ? getComputedStyle(ring).stroke : null,
    textHi: getComputedStyle(document.documentElement).getPropertyValue('--text-hi').trim(),
  };
});

/** The text-hi colour as `rgb(...)`, the way a computed stroke says it. */
const textHi = (page: Page) => page.evaluate(() => {
  const probe = document.createElement('span');
  probe.style.color = 'var(--text-hi)';
  document.body.append(probe);
  const value = getComputedStyle(probe).color;
  probe.remove();
  return value;
});

test('10-R20 A1, A5: a selected node keeps its selected border over its state colour, and a focused node has its own focus ring', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'e2e-r20-look', name: 'E2E r20 look', nodes: [
    { id: 'gate', kind: 'approval' },
    { id: 'after', kind: 'wait', secs: 5, needs: ['gate'] },
  ] });
  const id = startRun('e2e-r20-look');
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  await openRun(page, 'e2e-r20-look', id);
  await expectState(page, 'gate', 'approval-required', 'Approval required');
  const hi = await textHi(page);
  // Run view: the selected node's border is the selected colour, not its state's colour (A1).
  await runNode(page, 'gate').click();
  await expect.poll(async () => (await nodeLook(runNode(page, 'gate'))).box).toBe(hi);
  // A node with the keyboard focus shows a focus ring; the selected one, without the focus, shows none.
  await runNode(page, 'after').focus();
  await page.keyboard.press('Shift+Tab');
  await page.keyboard.press('Tab');
  await expect(runNode(page, 'after')).toBeFocused();
  const focused = await nodeLook(runNode(page, 'after'));
  expect(focused.ring, 'focus ring of the focused run node').not.toBeNull();
  expect(focused.ring).not.toBe('none');
  expect((await nodeLook(runNode(page, 'gate'))).ring).toBe('none');
  await page.keyboard.press('Escape');
  await expect(page.locator('.dialog-overlay')).toHaveCount(0);

  // Designer: the same for a node being edited (A5).
  await page.getByRole('button', { name: 'Edit e2e-r20-look' }).click();
  await nodeOn(page, 'gate').click();
  await expect.poll(async () => (await nodeLook(nodeOn(page, 'gate'))).box).toBe(hi);
  await nodeOn(page, 'after').focus();
  await page.keyboard.press('Shift+Tab');
  await page.keyboard.press('Tab');
  await expect(nodeOn(page, 'after')).toBeFocused();
  const designed = await nodeLook(nodeOn(page, 'after'));
  expect(designed.ring, 'focus ring of the focused designer node').not.toBeNull();
  expect(designed.ring).not.toBe('none');
  expect((await nodeLook(nodeOn(page, 'gate'))).ring).toBe('none');
});

test('10-R20 A4: the Dependency view toggle shows when it is on, also in forced colours', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'e2e-r20-dep', name: 'E2E r20 dep', nodes: [{ id: 'pause', kind: 'wait', secs: 5 }] });
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  await page.goto('/#/agents/workflows');
  await page.getByRole('button', { name: 'Edit e2e-r20-dep' }).click();
  const toggle = page.getByRole('button', { name: /^Dependency view/ });
  const look = () => toggle.evaluate((el) => { const s = getComputedStyle(el); return `${s.outlineStyle} ${s.outlineWidth} ${s.outlineColor}`; });
  // The view starts on: it is switched off first.
  if (await toggle.getAttribute('aria-pressed') === 'true') await toggle.click();
  await expect(toggle).toHaveAttribute('aria-pressed', 'false');
  await toggle.evaluate((el) => (el as HTMLElement).blur());
  const off = await look();
  await toggle.click();
  await expect(toggle).toHaveAttribute('aria-pressed', 'true');
  await toggle.evaluate((el) => (el as HTMLElement).blur());
  const on = await look();
  expect(on, 'a pressed toggle looks pressed').not.toBe(off);
  expect(on.startsWith('solid')).toBe(true);
  await page.emulateMedia({ forcedColors: 'active' });
  expect((await look()).startsWith('solid'), 'pressed in forced colours').toBe(true);
});

test('10-R20 A2, A3: a dialog gives the focus back to what opened it, after a refused Approve or Cancel run and after Escape on Reject', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'e2e-r20-focus', name: 'E2E r20 focus', nodes: [{ id: 'gate', kind: 'approval' }] });
  const id = startRun('e2e-r20-focus');
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  await page.route(TOOL, async (route) => {
    const sent = route.request().postData() ?? '';
    if (sent.includes('"workflowApprove"') || sent.includes('"workflowCancel"')) {
      await route.fulfill({ json: { text: 'orchestration: e2e refusal', structuredContent: null, isError: true } });
      return;
    }
    await route.continue();
  });
  await openRun(page, 'e2e-r20-focus', id);
  await expectState(page, 'gate', 'approval-required', 'Approval required');
  await runNode(page, 'gate').click();
  const approve = runPanel(page).getByRole('button', { name: 'Approve gate' });
  // A refused Approve: the focus comes back to Approve gate, never to the page under the drawer (A2).
  await approve.click();
  await page.getByRole('dialog', { name: 'Approve gate?' }).getByRole('button', { name: 'Approve' }).click();
  await expect(page.locator('.wf-run-said').and(page.getByRole('alert'))).toContainText('e2e refusal');
  await expect(approve).toBeEnabled();
  await expect(approve).toBeFocused();
  // A refused Cancel run: the same for Cancel run.
  const cancel = page.getByRole('button', { name: /^Cancel run/ });
  await cancel.click();
  await page.getByRole('dialog', { name: 'Cancel this run of e2e-r20-focus?' }).getByRole('button', { name: 'Cancel the run' }).click();
  await expect(page.locator('.wf-run-said').and(page.getByRole('alert'))).toContainText('e2e refusal');
  await expect(cancel).toBeEnabled();
  await expect(cancel).toBeFocused();
  // Reject's dialog focuses its reason on opening; Escape gives the focus back to Reject gate (A3).
  const reject = runPanel(page).getByRole('button', { name: 'Reject gate' });
  await reject.click();
  await expect(page.getByRole('dialog', { name: 'Reject gate?' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog', { name: 'Reject gate?' })).toHaveCount(0);
  await expect(reject).toBeFocused();
  await page.unroute(TOOL);
});

// Review round 21 of SPEC-10: a control that is disabled while its change is on its way gets the focus
// back when the change is refused, every time; a focused edge looks different from a selected one.

test('10-R21 A1, A2: after a refused Retry or Reject, twice in a row, the focus is back on the button, never on the page', async ({ page }) => {
  test.setTimeout(180_000);
  storeWorkflow({ id: 'e2e-r21-retry', name: 'E2E r21 retry', nodes: [
    { id: 'flaky', kind: 'agent', agent: 'e2e-writer', prompt: 'E2E-FAIL-ON-REQUEST please', retries: 0 },
  ] });
  storeWorkflow({ id: 'e2e-r21-reject', name: 'E2E r21 reject', nodes: [{ id: 'gate', kind: 'approval' }] });
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  const retryRun = startRun('e2e-r21-retry');
  const rejectRun = startRun('e2e-r21-reject');
  await page.route(TOOL, async (route) => {
    const sent = route.request().postData() ?? '';
    if (sent.includes('"workflowRetry"') || sent.includes('"workflowReject"')) {
      await new Promise((done) => setTimeout(done, 500));
      await route.fulfill({ json: { text: 'orchestration: e2e refusal', structuredContent: null, isError: true } });
      return;
    }
    await route.continue();
  });
  const onBody = () => page.evaluate(() => document.activeElement === null || document.activeElement === document.body);

  // Retry has no question: its own button is disabled while it is on its way (A1).
  await openRun(page, 'e2e-r21-retry', retryRun);
  await expectState(page, 'flaky', 'failed', 'Failed');
  await runNode(page, 'flaky').click();
  const retry = runPanel(page).getByRole('button', { name: 'Retry flaky' });
  for (let i = 1; i <= 2; i += 1) {
    await retry.focus();
    await page.keyboard.press('Enter');
    await expect(retry).toBeDisabled();
    expect(await onBody(), `focus on the page while retry ${i} is on its way`).toBe(false);
    await expect(retry).toBeEnabled();
    await expect(retry, `focus after refused retry ${i}`).toBeFocused();
  }

  // Reject's own Reject button is disabled while it is on its way; the dialog stays open (A2).
  await openRun(page, 'e2e-r21-reject', rejectRun);
  await expectState(page, 'gate', 'approval-required', 'Approval required');
  await runNode(page, 'gate').click();
  await runPanel(page).getByRole('button', { name: 'Reject gate' }).click();
  const dialog = page.getByRole('dialog', { name: 'Reject gate?' });
  await dialog.locator('textarea').fill('not now');
  // Its name is "Reject…" while it is on its way.
  const send = dialog.locator('button[type="submit"]');
  await expect(send).toHaveText('Reject');
  for (let i = 1; i <= 2; i += 1) {
    await send.focus();
    await page.keyboard.press('Enter');
    await expect(send).toBeDisabled();
    expect(await onBody(), `focus on the page while reject ${i} is on its way`).toBe(false);
    await expect(dialog.getByRole('alert')).toContainText('e2e refusal');
    await expect(send).toBeEnabled();
    await expect(send, `focus after refused reject ${i}`).toBeFocused();
  }
  await page.keyboard.press('Escape');
  await page.unroute(TOOL);
});

test('10-R21 A3: a focused edge has its own focus ring, apart from the selected edge', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'e2e-r21-edge', name: 'E2E r21 edge', nodes: [
    { id: 'a', kind: 'wait', secs: 5 }, { id: 'b', kind: 'wait', secs: 5, needs: ['a'] }, { id: 'c', kind: 'wait', secs: 5, needs: ['a'] },
  ] });
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  await page.goto('/#/agents/workflows');
  await page.getByRole('button', { name: 'Edit e2e-r21-edge' }).click();
  const ab = page.locator('[data-edge="a→b"]');
  const ac = page.locator('[data-edge="a→c"]');
  const ring = (edge: Locator) => edge.evaluate((g) => {
    const halo = g.querySelector('.wf-edge-focus');
    return halo ? getComputedStyle(halo).stroke : null;
  });
  await ab.focus();
  await page.keyboard.press('Enter');
  await expect(ab).toHaveAttribute('aria-pressed', 'true');
  await ac.focus();
  await page.keyboard.press('Shift+Tab');
  await page.keyboard.press('Tab');
  await expect(ac).toBeFocused();
  await expect(ac).toHaveAttribute('aria-pressed', 'false');
  const focused = await ring(ac);
  expect(focused, 'focus ring of the focused edge').not.toBeNull();
  expect(focused).not.toBe('none');
  expect(await ring(ab), 'the selected edge without the focus has no focus ring').toBe('none');
});

// Review round 22 of SPEC-10: Tab stays in a dialog that holds the focus; outside a dialog, a focused
// control disabled while busy holds the focus on its card or the designer and gets it back; an edge's
// line keeps its own colour inside its focus ring.

const focusOnBody = (page: Page) => page.evaluate(() => document.activeElement === null || document.activeElement === document.body);

test('10-R22 A1: Shift+Tab and Tab from a dialog that holds the focus while busy stay in the dialog', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'e2e-r22-start', name: 'E2E r22 start', nodes: [{ id: 'gate', kind: 'approval' }] });
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  await page.goto('/#/agents/workflows');
  await page.route(TOOL, async (route) => {
    if ((route.request().postData() ?? '').includes('"workflowStart"')) {
      await new Promise((done) => setTimeout(done, 3_000));
      await route.fulfill({ json: { text: 'orchestration: e2e refusal', structuredContent: null, isError: true } });
      return;
    }
    await route.continue();
  });
  await page.getByRole('button', { name: 'Start e2e-r22-start' }).click();
  const dialog = page.getByRole('dialog', { name: 'Start e2e-r22-start' });
  const inDialog = () => dialog.evaluate((d) => d.contains(document.activeElement));
  for (const key of ['Shift+Tab', 'Tab']) {
    const send = dialog.locator('button[type="submit"]');
    await expect(send).toHaveText('Start');
    await send.focus();
    await page.keyboard.press('Enter');
    await expect(send).toBeDisabled();
    await page.keyboard.press(key);
    expect(await inDialog(), `${key} while busy stays in the dialog`).toBe(true);
    // The refusal is a toast; the dialog stays open with Start enabled again.
    await expect(send).toHaveText('Start', { timeout: 10_000 });
    await expect(send).toBeEnabled();
    expect(await inDialog(), `after ${key} and the refusal`).toBe(true);
  }
  await page.keyboard.press('Escape');
  await page.unroute(TOOL);
});

test('10-R22 A2: Edit, Check and Save on the Workflows page keep the focus off the page while busy and get it back', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'e2e-r22-page', name: 'E2E r22 page', nodes: [{ id: 'pause', kind: 'wait', secs: 5 }] });
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  await page.goto('/#/agents/workflows');
  await page.route(TOOL, async (route) => {
    const sent = route.request().postData() ?? '';
    if (sent.includes('"workflowShow"') || sent.includes('"workflowValidate"')) {
      await new Promise((done) => setTimeout(done, 1_500));
      await route.continue();
      return;
    }
    if (sent.includes('"workflowSave"')) {
      await new Promise((done) => setTimeout(done, 1_500));
      await route.fulfill({ json: { text: 'orchestration: e2e refusal', structuredContent: null, isError: true } });
      return;
    }
    await route.continue();
  });
  const edit = page.getByRole('button', { name: 'Edit e2e-r22-page' });
  await edit.focus();
  await page.keyboard.press('Enter');
  await expect(edit).toBeDisabled();
  expect(await focusOnBody(page), 'focus on the page while Edit is busy').toBe(false);
  await expect(canvas(page)).toBeVisible({ timeout: 15_000 });
  expect(await focusOnBody(page), 'focus on the page after Edit').toBe(false);

  const check = page.getByRole('button', { name: 'Check', exact: true });
  await check.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('button', { name: 'Checking…' })).toBeDisabled();
  expect(await focusOnBody(page), 'focus on the page while Check is busy').toBe(false);
  await expect(check).toBeEnabled({ timeout: 10_000 });
  await expect(check).toBeFocused();

  await nodeOn(page, 'pause').click();
  await panel(page).getByRole('textbox', { name: 'Wait (seconds)' }).fill('7');
  const save = page.getByTestId('workflow-blade').locator('.blade-foot > button').nth(1);
  await expect(save).toHaveText('Save');
  await save.focus();
  await page.keyboard.press('Enter');
  await expect(save).toBeDisabled();
  expect(await focusOnBody(page), 'focus on the page while Save is busy').toBe(false);
  await expect(save).toHaveText('Save', { timeout: 10_000 });
  await expect(save).toBeEnabled();
  await expect(save).toBeFocused();
  await page.unroute(TOOL);
});

test('10-R22 A3: Escape from Connect, and a refused Add need, keep the focus and the designer keys', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'e2e-r22-keys', name: 'E2E r22 keys', nodes: [
    { id: 'a', kind: 'wait', secs: 5 }, { id: 'b', kind: 'wait', secs: 5, needs: ['a'] },
  ] });
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  await page.goto('/#/agents/workflows');
  await page.getByRole('button', { name: 'Edit e2e-r22-keys' }).click();
  const nodes = canvas(page).locator('[data-node-id]');
  await expect(nodes).toHaveCount(2);
  await nodeOn(page, 'a').click();
  const connectButton = page.getByRole('toolbar', { name: 'Designer tools' }).getByRole('button', { name: /^Connect/ });
  await connectButton.focus();
  await page.keyboard.press('Escape');
  await expect(connectButton).toBeDisabled();
  expect(await focusOnBody(page), 'focus on the page after Escape from Connect').toBe(false);
  await page.keyboard.press('w');
  await expect(nodes).toHaveCount(3);

  // a needing b would make a cycle: refused, and the focus stays on Add need.
  await nodeOn(page, 'a').click();
  await panel(page).getByRole('combobox', { name: 'Add a need' }).selectOption('b');
  const add = panel(page).getByRole('button', { name: 'Add need' });
  await add.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('status').filter({ hasText: 'would make a cycle' })).toBeVisible();
  expect(await focusOnBody(page), 'focus on the page after a refused Add need').toBe(false);
  await expect(add).toBeFocused();
});

test('10-R22 A4: a focused edge keeps its line on the canvas colour inside its focus ring', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'e2e-r22-edge', name: 'E2E r22 edge', nodes: [
    { id: 'a', kind: 'wait', secs: 5 }, { id: 'b', kind: 'wait', secs: 5, needs: ['a'] },
  ] });
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  await page.goto('/#/agents/workflows');
  await page.getByRole('button', { name: 'Edit e2e-r22-edge' }).click();
  const ab = page.locator('[data-edge="a→b"]');
  await ab.focus();
  await page.keyboard.press('Shift+Tab');
  await page.keyboard.press('Tab');
  await expect(ab).toBeFocused();
  const look = await ab.evaluate((g) => {
    const gap = g.querySelector('.wf-edge-gap');
    const halo = g.querySelector('.wf-edge-focus');
    const backdrop = document.querySelector('.wf-backdrop');
    return {
      gap: gap ? getComputedStyle(gap).stroke : null,
      gapWidth: gap ? parseFloat(getComputedStyle(gap).strokeWidth) : 0,
      haloWidth: halo ? parseFloat(getComputedStyle(halo).strokeWidth) : 0,
      canvas: backdrop ? getComputedStyle(backdrop).fill : null,
      order: [...g.children].map((c) => c.getAttribute('class')),
    };
  });
  expect(look.gap, 'the line sits on the canvas colour inside the ring').toBe(look.canvas);
  expect(look.haloWidth).toBeGreaterThan(look.gapWidth);
  // The arrowhead (7 × 1.5 = 10.5 px) fits on the gap.
  expect(look.gapWidth).toBeGreaterThanOrEqual(11);
  expect(look.order.indexOf('wf-edge-focus')).toBeLessThan(look.order.indexOf('wf-edge-gap'));
  expect(look.order.indexOf('wf-edge-gap')).toBeLessThan(look.order.indexOf('wf-edge-line'));
});

// Review round 23 of SPEC-10: the focus never waits on the page: not after "Save without them", nor after
// the editor closes or a row goes; Escape moves it only off what it disables; giving it back does not
// scroll; the arrowhead keeps one size in the focus ring.

test('10-R23 A1, A4: after "Save without them" the focus waits on the editor, and comes back to Save without scrolling', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'e2e-r23-keys', name: 'E2E r23 keys', nodes: [{ id: 'pause', kind: 'wait', secs: 5 }] });
  const db = openAxDb(ALPHA_DIR);
  try {
    db.prepare('UPDATE orch_workflows SET body = ? WHERE id = ?')
      .run(JSON.stringify({ id: 'e2e-r23-keys', name: 'E2E r23 keys', colour: 'teal', nodes: [{ id: 'pause', kind: 'wait', secs: 5 }] }), 'e2e-r23-keys');
  } finally {
    db.close();
  }
  await page.setViewportSize({ width: 1280, height: 700 });
  await connect(page);
  await page.goto('/#/agents/workflows');
  await page.getByRole('button', { name: 'Edit e2e-r23-keys' }).click();
  await expect(canvas(page)).toBeVisible();
  await page.route(TOOL, async (route) => {
    if ((route.request().postData() ?? '').includes('"workflowSave"')) {
      await new Promise((done) => setTimeout(done, 2_500));
      await route.fulfill({ json: { text: 'orchestration: e2e refusal', structuredContent: null, isError: true } });
      return;
    }
    await route.continue();
  });
  const save = page.getByTestId('workflow-blade').locator('.blade-foot > button').nth(1);
  await save.focus();
  await page.keyboard.press('Enter');
  const ask = page.getByRole('dialog', { name: 'Save without the unknown keys?' });
  await ask.getByRole('button', { name: 'Save without them' }).focus();
  await page.keyboard.press('Enter');
  await expect(save).toBeDisabled();
  for (const wait of [100, 700]) {
    await page.waitForTimeout(wait);
    expect(await focusOnBody(page), `focus on the page ${wait} ms into the save`).toBe(false);
  }
  // The person scrolls away while the save is on its way: the focus coming back does not scroll (A4).
  const main = page.locator('#main-content');
  await main.evaluate((el) => { el.scrollTop = 0; });
  await expect(save).toBeEnabled({ timeout: 10_000 });
  await expect(save).toBeFocused();
  expect(await main.evaluate((el) => el.scrollTop), 'scroll after the focus came back').toBe(0);
  await page.unroute(TOOL);
});

test('10-R23 A2: Escape on the graph list or Zoom in keeps the focus there', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'e2e-r23-esc', name: 'E2E r23 esc', nodes: [
    { id: 'a', kind: 'wait', secs: 5 }, { id: 'b', kind: 'wait', secs: 5, needs: ['a'] },
  ] });
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  await page.goto('/#/agents/workflows');
  await page.getByRole('button', { name: 'Edit e2e-r23-esc' }).click();
  const list = page.locator('.wf-list').filter({ has: page.locator('#wf-list-title') });
  const item = list.getByRole('button', { name: /^a\b/ }).first();
  await item.click();
  await item.focus();
  await page.keyboard.press('Escape');
  await expect(item).toBeFocused();
  await nodeOn(page, 'a').click();
  const zoom = page.getByRole('button', { name: /^Zoom in/ });
  await zoom.focus();
  await page.keyboard.press('Escape');
  await expect(zoom).toBeFocused();
});

test('10-R23 A3: the arrowhead has one size, whatever the line width', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'e2e-r23-arrow', name: 'E2E r23 arrow', nodes: [
    { id: 'a', kind: 'wait', secs: 5 }, { id: 'b', kind: 'wait', secs: 5, needs: ['a'] },
  ] });
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  await page.goto('/#/agents/workflows');
  await page.getByRole('button', { name: 'Edit e2e-r23-arrow' }).click();
  const marker = canvas(page).locator('marker#wf-arrow');
  await expect(marker).toHaveAttribute('markerUnits', 'userSpaceOnUse');
  const size = Number(await marker.getAttribute('markerWidth'));
  // It fits in the 12 px gap inside the focus ring.
  expect(size).toBeLessThanOrEqual(11);
  expect(size).toBeGreaterThanOrEqual(9);
});

test('10-R23 A5: after the editor closes or a row goes, the focus is on the page\'s controls, not on the page', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'a-r23-close', name: 'A r23 close', nodes: [{ id: 'pause', kind: 'wait', secs: 5 }] });
  storeWorkflow({ id: 'a-r23-gone', name: 'A r23 gone', nodes: [{ id: 'pause', kind: 'wait', secs: 5 }] });
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  await page.goto('/#/agents/workflows');
  // Ids that sort first, so both rows are on the table's first page in a full run.
  const edit = page.getByRole('button', { name: 'Edit a-r23-close' });
  // Close by keyboard: back on its Edit.
  await edit.click();
  await expect(canvas(page)).toBeVisible();
  await page.getByRole('button', { name: 'Close', exact: true }).focus();
  await page.keyboard.press('Enter');
  await expect(canvas(page)).toHaveCount(0);
  await expect(edit).toBeFocused();
  // A save that closes the editor: back on its Edit.
  await edit.click();
  await nodeOn(page, 'pause').click();
  await panel(page).getByRole('textbox', { name: 'Wait (seconds)' }).fill('6');
  await page.getByRole('button', { name: 'Save', exact: true }).focus();
  await page.keyboard.press('Enter');
  await expect(canvas(page)).toHaveCount(0, { timeout: 15_000 });
  await expect(edit).toBeFocused();
  // Delete a row by keyboard: the focus stays on the Workflows card.
  await page.getByRole('button', { name: 'Delete a-r23-gone' }).focus();
  await page.keyboard.press('Enter');
  await page.getByRole('dialog', { name: 'Delete a-r23-gone?' }).getByRole('button', { name: 'Delete' }).focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('button', { name: 'Delete a-r23-gone' })).toHaveCount(0, { timeout: 15_000 });
  await expect.poll(() => focusOnBody(page)).toBe(false);
});

// Fix batch 11 (the flakes "07-05: Delete asks first" and "10-R23 A5"): a list read that was answered before a
// delete, and arrives after it, must not bring the deleted row back, and the reload after the delete is a new read.
test('11-fix: a list read on its way when a workflow is deleted does not show the deleted row again', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'a-fix-keep', name: 'A fix keep', nodes: [{ id: 'pause', kind: 'wait', secs: 5 }] });
  storeWorkflow({ id: 'a-fix-gone', name: 'A fix gone', nodes: [{ id: 'pause', kind: 'wait', secs: 5 }] });
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  await page.goto('/#/agents/workflows');
  await expect(page.getByRole('button', { name: 'Delete a-fix-gone' })).toBeVisible({ timeout: 20_000 });
  // The next list read is answered by the server at once (a-fix-gone still stored) and handed to the page
  // only after the delete, as a slow answer under load would be.
  let release: () => void = () => {};
  const released = new Promise<void>((resolve) => { release = resolve; });
  let held = 'none';
  let lists = 0;
  await page.route(TOOL, async (route) => {
    const args = route.request().postDataJSON() as { arguments?: { action?: string }; action?: string };
    if ((args.arguments?.action ?? args.action) !== 'workflows') return route.continue();
    lists += 1;
    if (held !== 'none') return route.continue();
    held = 'asked';
    const response = await route.fetch();
    held = 'answered';
    await released;
    return route.fulfill({ response });
  });
  // A save reloads the list: that read is the held one.
  await page.getByRole('button', { name: 'Edit a-fix-keep' }).click();
  await nodeOn(page, 'pause').click();
  await panel(page).getByRole('textbox', { name: 'Wait (seconds)' }).fill('6');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(canvas(page)).toHaveCount(0, { timeout: 15_000 });
  await expect.poll(() => held).toBe('answered');
  expect(lists).toBe(1);
  // The delete, while that read is on its way.
  await page.getByRole('button', { name: 'Delete a-fix-gone' }).click();
  const ask = page.getByRole('dialog', { name: 'Delete a-fix-gone?' });
  // The delete's own answer is read, so a refusal is named here. In full gate runs the server
  // refused it with "database is locked" (fix batch 11, part C: the delete read before it wrote,
  // and SQLite does not let such a transaction wait for another writer); the page said so in an
  // error toast, which was gone again by the end of the 10 s the story then waited.
  const answer = page.waitForResponse((response) => response.url().includes('/remote/tools/') && (response.request().postData() ?? '').includes('"workflowDelete"'));
  await ask.getByRole('button', { name: 'Delete' }).click();
  const answered = await (await answer).json() as { isError?: boolean; text?: string };
  expect(answered.isError ?? false, `the delete was refused: ${answered.text ?? ''}`).toBe(false);
  await expect(ask).toHaveCount(0);
  expect(ax('workflow', 'list')).not.toContain('a-fix-gone');
  // The reload after the delete is its own read, not the held one.
  await expect.poll(() => lists).toBe(2);
  await expect(page.getByRole('button', { name: 'Delete a-fix-gone' })).toHaveCount(0);
  // The held answer, with the deleted row, arrives last and is not shown.
  release();
  await page.waitForTimeout(1_000);
  await expect(page.getByRole('button', { name: 'Delete a-fix-gone' })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Edit a-fix-keep' })).toBeVisible();
  await page.unroute(TOOL);
});

// Fix batch 11, part C: a question asked on a row that goes away while it is open (here a run that
// ended elsewhere, so the next read no longer offers Cancel on it) is closed with a message, never
// silently, and the focus stays on the page's controls.
test('11-fix: a question whose row goes away while it is open closes with a message', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'a-fixc-wait', name: 'A fixc wait', nodes: [{ id: 'gate', kind: 'approval' }] });
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  const id = startRun('a-fixc-wait');
  await page.goto('/#/agents/workflows');
  const cancel = page.getByRole('button', { name: `Cancel a-fixc-wait run ${id.slice(0, 8)}` });
  await expect(cancel).toBeVisible({ timeout: 20_000 });
  await cancel.click();
  const ask = page.getByRole('dialog', { name: 'Cancel this run of a-fixc-wait?' });
  await expect(ask).toBeVisible();
  ax('workflow', 'cancel', id);
  // The runs are read again every 5 s: the ended run offers no Cancel, so its question goes.
  await expect(ask).toHaveCount(0, { timeout: 20_000 });
  await expect(page.getByRole('status').filter({ hasText: `Nothing was done: a-fixc-wait run ${id.slice(0, 8)} changed while "Cancel this run of a-fixc-wait?" was open` })).toBeVisible();
  await expect(cancel).toHaveCount(0);
  await expect.poll(() => focusOnBody(page)).toBe(false);
  // Nothing was cancelled from here: the run was cancelled once, by the command line.
  expect(runStatus(id).state).toBe('cancelled');
  expect(audited('workflow.cancel', id)).toBe(1);
});

// Review round 24 of SPEC-10: the Edit the focus goes back to is this page's, not a hidden page's
// button with the same name.

test('10-R24 A1: after Close, the focus goes to the workflow\'s Edit, also with a schedule of the same id on a visited page', async ({ page }) => {
  test.setTimeout(120_000);
  storeWorkflow({ id: 'a-r24-twin', name: 'A r24 twin', nodes: [{ id: 'pause', kind: 'wait', secs: 5 }] });
  try { ax('schedule', 'delete', 'a-r24-twin'); } catch { /* not there yet */ }
  storeSchedule({ id: 'a-r24-twin', workflow: 'a-r24-twin', trigger: { kind: 'manual' } }, false);
  await page.setViewportSize({ width: 1280, height: 1000 });
  await connect(page);
  // The Schedules page first: it stays mounted, hidden, with its own "Edit a-r24-twin".
  await page.goto('/#/agents/schedules');
  await page.reload();
  await expect(page.getByRole('button', { name: 'Edit a-r24-twin' })).toBeVisible({ timeout: 20_000 });
  // In the app, not a new load, so the Schedules page stays mounted.
  await page.evaluate(() => { window.location.hash = '#/agents/workflows'; });
  await expect(page.locator('[aria-label="Edit a-r24-twin"]')).toHaveCount(2);
  // The hidden Schedules page's button comes first in the document.
  expect(await page.evaluate(() => document.querySelector('[aria-label="Edit a-r24-twin"]')?.closest('[hidden]') !== null)).toBe(true);
  const edit = page.getByRole('button', { name: 'Edit a-r24-twin' });
  await expect(edit).toBeVisible();
  await edit.click();
  await expect(canvas(page)).toBeVisible();
  await page.getByRole('button', { name: 'Close', exact: true }).focus();
  await page.keyboard.press('Enter');
  await expect(canvas(page)).toHaveCount(0);
  await expect(edit).toBeFocused();
});
