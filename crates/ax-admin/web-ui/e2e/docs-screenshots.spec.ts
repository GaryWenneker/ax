import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { PAGES } from '../src/pages';

// Documentation screenshots of every ax-admin page, for the website (site/public/screenshots).
// It runs only when AX_E2E_SCREENSHOTS names a folder, against the seeded harness, so the
// pictures show the throwaway projects of tools/ax-admin-e2e.sh and nothing of a real project:
//
//   AX_E2E_SEED_ORCHESTRATION=1 AX_E2E_SCREENSHOTS="$PWD/site/public/screenshots" \
//     AX_E2E_PLAYWRIGHT_ARGS="e2e/docs-screenshots.spec.ts" tools/ax-admin-e2e.sh AX AX_ADMIN
//
// One picture per page of src/pages.ts, named ax-admin-page-<id>.png, so a new page gets its
// picture without a change here. The extra pictures at the end show a detail that a list alone
// does not: an open rule, an agent's run tab, the workflow designer and a run.
const SHOTS = process.env.AX_E2E_SCREENSHOTS ?? '';
test.skip(!SHOTS || process.env.AX_E2E_SEEDED !== '1', 'needs AX_E2E_SCREENSHOTS and AX_E2E_SEED_ORCHESTRATION=1');
test.describe.configure({ mode: 'serial' });

const env = (name: string): string => process.env[name] ?? '';
const ALPHA = env('AX_E2E_ALPHA_URL');
const ALPHA_DIR = env('AX_E2E_ALPHA_DIR');
const ADMIN_KEY = env('AX_E2E_ADMIN_KEY');
const AX = env('AX_E2E_AX_BIN');
const NAME = 'Alpha';
const SAMPLE = path.resolve(process.cwd(), '../../../site/scripts/sample-project');

const ax = (...args: string[]) => execFileSync(AX, args, { cwd: ALPHA_DIR, stdio: 'pipe' }).toString();

test.use({ viewport: { width: 1440, height: 900 } });

test.beforeAll(() => {
  fs.mkdirSync(SHOTS, { recursive: true });
  // Something to look at on the code, memory and activity pages. A step that this build of ax
  // refuses is skipped: the page is then shown as it is.
  // A small code base instead of the one-function fixture, so the graph, search and files pages
  // have structure to show. The same sample project as the CLI pictures use
  // (site/scripts/capture-cli-screenshots.mjs).
  fs.cpSync(SAMPLE, ALPHA_DIR, { recursive: true });
  const steps: string[][] = [
    ['sync', '.'],
    ['remember', 'Invoices are charged in cents, never in floating point euros', '--trigger', 'money-in-cents'],
    ['remember', 'The ledger is append-only; a correction is a new row', '--trigger', 'ledger-append-only'],
    ['remember', 'Search results are ordered by recorded amount, then by date', '--trigger', 'search-order'],
    ['explore', 'how is a payment recorded in the ledger'],
    ['search', 'record_payment'],
    ['recall', '--cue', 'money-in-cents'],
  ];
  for (const step of steps) {
    try { ax(...step); } catch { /* shown as it is */ }
  }
  // Project intelligence: a topic note, versioned artifacts, kept turns and proposed memories.
  const axIn = (input: string, ...args: string[]) => execFileSync(AX, args, { cwd: ALPHA_DIR, stdio: 'pipe', input }).toString();
  const intel: (() => void)[] = [
    () => ax('notes', 'set', 'ledger', '--description', 'How the ledger records money', '--body', 'Amounts are integer cents.\nA correction is a new row; rows are never changed.\n- 2026-12-10: moved rounding into Money::from_cents\n- 2026-12-11: search orders by amount, then date'),
    () => axIn('# Ledger rounding plan\n\n1. Store cents\n2. Round once at the edge\n', 'artifact', 'create', '--title', 'Ledger rounding plan', '--kind', 'plan', '--topic', 'ledger'),
    () => axIn('# Ledger rounding plan\n\n1. Store cents as i64\n2. Round once, at the edge, half to even\n3. Add a property test for sums\n', 'artifact', 'update', 'ledger-rounding-plan', '--note', 'half to even and a property test'),
    () => axIn('# Payments overview\n\n- record_payment writes one ledger row\n- refunds are negative rows\n', 'artifact', 'create', '--title', 'Payments overview', '--kind', 'overview', '--topic', 'ledger'),
    () => axIn('# Search review\n\nOrdering by amount then date is stable.\n', 'artifact', 'create', '--title', 'Search ordering review', '--kind', 'review', '--topic', 'search'),
    () => axIn('Fix the ledger total that was off by one cent', 'turn', 'begin', '--prompt-stdin'),
    () => axIn('The ledger total is right again: rounding happens once, in Money::from_cents. Next: a property test for sums.', 'turn', 'finish', '--outcome-stdin'),
    () => axIn('Order search results by amount, then date', 'turn', 'begin', '--prompt-stdin'),
    () => axIn('Search now orders by recorded amount, then by date; the ledger index covers both.', 'turn', 'finish', '--outcome-stdin'),
    () => ax('tool', 'ax_intel', '--args', JSON.stringify({ action: 'propose', kind: 'decision', title: 'Round money once, at the edge', body: 'All amounts stay integer cents; rounding happens once, in Money::from_cents, half to even.', trigger: 'ledger-rounding', topic: 'ledger' })),
    () => ax('tool', 'ax_intel', '--args', JSON.stringify({ action: 'propose', kind: 'lesson', title: 'A ledger sum needs a property test', body: 'The off-by-one-cent total was found by hand; a property test over random sums catches it.', trigger: 'ledger-sum-test', topic: 'ledger' })),
  ];
  for (const step of intel) {
    try { step(); } catch { /* shown as it is */ }
  }
  // Model use for the Usage page: one made-up Claude Code transcript in the harness's own
  // home folder (tools/ax-admin-e2e.sh points HOME into its temp directory). Ax reads it
  // when the page opens.
  const slug = ALPHA_DIR.replace(/[^A-Za-z0-9]/g, '-');
  const transcript = path.join(os.homedir(), '.claude', 'projects', slug, 'docs-sample.jsonl');
  const turn = (id: string, model: string, input: number, output: number, cacheRead: number) => JSON.stringify({
    type: 'assistant', timestamp: new Date().toISOString(), requestId: id,
    message: { id, role: 'assistant', model, usage: { input_tokens: input, output_tokens: output, cache_read_input_tokens: cacheRead } },
  });
  fs.mkdirSync(path.dirname(transcript), { recursive: true });
  fs.writeFileSync(transcript, `${[
    turn('m1', 'claude-sonnet', 18_400, 2_100, 96_000),
    turn('m2', 'claude-sonnet', 9_200, 3_400, 121_000),
    turn('m3', 'claude-haiku', 6_100, 900, 14_000),
  ].join('\n')}\n`);
});

test.beforeEach(async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.addInitScript(() => {
    window.localStorage.setItem('ax-admin:mode', 'hardcore');
    // The website's pictures of ax-admin use its "Cursor frost" accent, the accent of the site.
    window.localStorage.setItem('ax-admin:accent', 'cursor');
  });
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
  await expect(page.getByTestId('active-name')).toHaveText(NAME, { timeout: 20_000 });
  const overlay = page.locator('.dialog-overlay');
  await expect(async () => {
    if (await overlay.count()) await page.keyboard.press('Escape');
    await expect(overlay).toHaveCount(0, { timeout: 1_000 });
  }).toPass({ timeout: 10_000 });
}

/** The page has stopped loading: no request in flight and no busy region for a moment. */
async function settled(page: Page) {
  await page.waitForLoadState('networkidle').catch(() => undefined);
  await expect(page.locator('.page-frame:not([hidden]) [aria-busy="true"]')).toHaveCount(0, { timeout: 15_000 }).catch(() => undefined);
  await page.waitForTimeout(600);
}

async function shot(page: Page, name: string) {
  await settled(page);
  await page.screenshot({ path: path.join(SHOTS, `${name}.png`) });
}

/** Pages that show nothing until something is asked: what to type there. */
const FILLS: Record<string, { text: string }> = {
  'code-search': { text: 'record' },
  'code-symbol': { text: 'record_payment' },
  'code-explore': { text: 'How is a payment recorded in the ledger?' },
  'shared-capture': { text: 'Always store money in cents, never in floating point euros' },
};

for (const def of PAGES) {
  test(`page ${def.id}`, async ({ page }) => {
    await connect(page);
    await page.goto(`/#${def.path}`);
    await expect(page.locator('.page-frame:not([hidden])')).toBeVisible();
    // The page that was asked for, not the first page a refused route falls back to.
    await expect(page).toHaveURL(new RegExp(`#${def.path.replace(/[/]/g, '\\/')}`));
    const fill = FILLS[def.id];
    if (fill) {
      const box = page.locator('.page-frame:not([hidden])').locator('input:not([type=checkbox]):not([type=radio]), textarea').first();
      await box.fill(fill.text);
      await box.press('Enter');
    }
    await shot(page, `ax-admin-page-${def.id}`);
  });
}

/** `needs`: an environment variable the picture needs; without it the picture is skipped. */
const DETAILS: readonly { name: string; route: string; needs?: string; ready?: (page: Page) => Promise<void> }[] = [
  {
    // Artifacts: one artifact open in its blade, with the version picker.
    name: 'ax-admin-detail-artifact', route: '/#/memory/artifacts/ledger-rounding-plan',
    ready: async (page) => {
      const blade = page.getByRole('dialog', { name: 'Ledger rounding plan' });
      await expect(blade.getByTestId('artifact-body')).toBeVisible({ timeout: 15_000 });
    },
  },
  {
    // Artifacts: the coloured changes between two versions.
    name: 'ax-admin-detail-artifact-diff', route: '/#/memory/artifacts/ledger-rounding-plan',
    ready: async (page) => {
      const blade = page.getByRole('dialog', { name: 'Ledger rounding plan' });
      await blade.getByRole('tab', { name: 'Changes' }).click();
      await expect(blade.getByTestId('artifact-diff')).toContainText('+3. Add a property test', { timeout: 15_000 });
    },
  },
  {
    // Project intelligence: one topic in its blade, with the note, memories, artifacts and turns.
    name: 'ax-admin-detail-intel-topic', route: '/#/memory/intel/ledger',
    ready: async (page) => {
      const blade = page.getByRole('dialog', { name: 'ledger' });
      await expect(blade.getByTestId('topic-note')).toBeVisible({ timeout: 15_000 });
    },
  },
  {
    // Project intelligence: what a preflight shows under Earlier work for a prompt.
    name: 'ax-admin-detail-intel-earlier-work', route: '/#/memory/intel',
    ready: async (page) => {
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('searchbox', { name: 'Prompt' }).fill('why was the ledger total off by one cent?');
      await frame.getByRole('button', { name: 'Show', exact: true }).click();
      await expect(frame.getByTestId('intel-preview')).toContainText('Earlier work on ledger');
      await frame.getByTestId('intel-preview').scrollIntoViewIfNeeded();
    },
  },
  {
    // The update banner. Shown only when the harness runs ax-admin with
    // AX_ADMIN_TEST_LATEST (honoured in test mode only) set to a newer version.
    name: 'ax-admin-detail-update-banner', route: '/#/overview', needs: 'AX_ADMIN_TEST_LATEST',
    ready: async (page) => {
      await expect(page.getByTestId('update-banner')).toBeVisible({ timeout: 15_000 });
      await expect(page.getByTestId('update-badge')).toBeVisible();
    },
  },
  {
    name: 'ax-admin-detail-agent-run', route: '/#/shared/agents/e2e-writer',
    ready: async (page) => { await page.locator('.page-frame:not([hidden])').locator('[role=tab], button').filter({ hasText: /^Run$/ }).first().click(); },
  },
  {
    // The agent editor: one section of the shared form layout, with its footer.
    name: 'ax-admin-detail-agent-editor', route: '/#/shared/agents/e2e-writer',
    ready: async (page) => {
      await page.locator('.page-frame:not([hidden]) .detail-card').getByRole('button', { name: 'Edit', exact: true }).click();
      const editor = page.getByRole('dialog', { name: 'Edit e2e-writer' });
      await editor.getByRole('navigation', { name: 'Sections' }).getByRole('button', { name: 'Context', exact: true }).click();
    },
  },
  {
    name: 'ax-admin-detail-rule-editor', route: '/#/shared/rules',
    ready: async (page) => {
      await page.locator('.page-frame:not([hidden])').getByRole('button', { name: 'Edit', exact: true }).first().click();
      await expect(page.getByRole('dialog')).toBeVisible();
    },
  },
  { name: 'ax-admin-detail-spec', route: '/#/policy/specs/billing' },
  {
    // Settings → This browser → Multi color: each sidebar group in its own colour.
    name: 'ax-admin-detail-accent-multi', route: '/#/system/settings',
    ready: async (page) => {
      await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'This browser', exact: true }).click();
      await page.getByRole('radiogroup', { name: 'Accent color' }).getByRole('radio', { name: 'Multi color' }).click();
      await page.waitForTimeout(400);
    },
  },
  {
    // Settings → Local models: search and answer models with what each can do, reachability and the download button.
    name: 'ax-admin-detail-semantic-search', route: '/#/system/settings',
    ready: async (page) => {
      await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Local models', exact: true }).click();
      await expect(page.getByTestId('semantic-models')).toBeVisible();
      await page.waitForTimeout(1500);
    },
  },
  {
    // History: one box, a question in plain words, answered from all history and the memories.
    name: 'ax-admin-detail-history-question', route: '/#/memory/history',
    ready: async (page) => {
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('radio', { name: 'All time' }).click();
      await frame.getByRole('searchbox', { name: 'Search all history' }).fill('why was the ledger total wrong?');
      await frame.getByRole('button', { name: 'Search', exact: true }).click();
      await expect(frame.getByTestId('history-answer')).toBeVisible();
      await expect(frame.locator('.skeleton')).toHaveCount(0, { timeout: 30_000 });
      await expect(frame.getByTestId('history-memories')).toContainText('Ledger total was off by one cent');
      await expect(frame.getByTestId('history-reply').locator('[data-done=true]')).toBeVisible({ timeout: 15_000 });
    },
  },
  {
    // Settings → Local models, scrolled to the answer models: what each model can do, and the note that it never replaces the agent.
    name: 'ax-admin-detail-local-models', route: '/#/system/settings',
    ready: async (page) => {
      await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Local models', exact: true }).click();
      await expect(page.getByTestId('model-agent-note')).toBeVisible();
      const answers = page.getByTestId('answer-models');
      await expect(answers).toBeVisible();
      // One active answer model (listed first, green) and one installed with its Activate button.
      await expect(answers.locator('li').first()).toHaveAttribute('data-state', 'active');
      await expect(answers.getByTestId('model-active')).toBeVisible();
      await expect(answers.getByTestId('model-activate')).toBeVisible();
      await answers.scrollIntoViewIfNeeded();
      await page.waitForTimeout(800);
    },
  },
  {
    // History with an answer model on: the model's reaction on the question and its Markdown answer.
    // Needs an answer model installed in the e2e sandbox (AX_MODELS_DIR); it waits for the whole answer.
    name: 'ax-admin-detail-history-model-answer', route: '/#/memory/history',
    ready: async (page) => {
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('radio', { name: 'All time' }).click();
      await frame.getByRole('searchbox', { name: 'Search all history' }).fill('why was the ledger total wrong?');
      await frame.getByRole('button', { name: 'Search', exact: true }).click();
      await expect(frame.getByTestId('model-answer')).toBeVisible({ timeout: 60_000 });
      await expect(frame.getByTestId('model-answer').and(frame.locator('[data-done=true]'))).toBeVisible({ timeout: 120_000 });
      await expect(frame.getByTestId('history-reaction')).toBeVisible();
      await page.waitForTimeout(600);
    },
  },
  {
    // History while a question is answered: the CLI's spinner and words, animated.
    name: 'ax-admin-detail-history-thinking', route: '/#/memory/history',
    ready: async (page) => {
      await page.emulateMedia({ reducedMotion: 'no-preference' });
      await page.route('**/api/remote/tools/ax_history', async (route) => { await new Promise((r) => setTimeout(r, 4_000)); await route.continue(); });
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('radio', { name: 'All time' }).click();
      await frame.getByRole('searchbox', { name: 'Search all history' }).fill('wat heb ik vorige week gedaan?');
      await frame.getByRole('button', { name: 'Search', exact: true }).click();
      await expect(frame.getByTestId('thinking')).toBeVisible();
      await page.waitForTimeout(1_200);
    },
  },
  {
    // Code → Search with a question: it points to History instead of finding no symbol.
    name: 'ax-admin-detail-search-question', route: '/#/code/search',
    ready: async (page) => {
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('searchbox', { name: 'Symbol search' }).fill('wat is er eergisteren gedaan?');
      await frame.getByRole('button', { name: 'Run', exact: true }).click();
      await expect(frame.getByTestId('search-in-history').or(frame.locator('.code-history-hint'))).toBeVisible({ timeout: 30_000 });
    },
  },
  {
    // Agents → Import agents: agent files on this computer that Ax does not manage yet.
    name: 'ax-admin-agents-import', route: '/#/shared/agents',
    ready: async (page) => {
      const dir = path.join(ALPHA_DIR, '.claude', 'agents');
      fs.mkdirSync(dir, { recursive: true });
      fs.writeFileSync(path.join(dir, 'ledger-auditor.md'), '---\nname: ledger-auditor\ndescription: Checks every ledger change for rounding and currency errors\n---\nReview changes under src/ledger.rs.\n');
      await page.reload();
      await page.locator('.page-frame:not([hidden])').getByRole('button', { name: /^Import agents/ }).click();
      await expect(page.getByRole('dialog')).toBeVisible({ timeout: 30_000 });
    },
  },
  {
    // Call log with one ax_search call open: what was sent to ax and what it answered.
    name: 'ax-admin-detail-call-exchange', route: '/#/activity/logs',
    ready: async (page) => {
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('button', { name: /^Show details of call/ }).first().click();
      const sent = frame.getByRole('heading', { name: 'Sent to ax' });
      await expect(sent).toBeVisible({ timeout: 30_000 });
      await sent.evaluate((el) => el.closest('tr')?.previousElementSibling?.scrollIntoView({ block: 'start' }));
    },
  },
  {
    // Usage, scrolled to the cards that say where model use comes from and what was saved.
    name: 'ax-admin-detail-usage-cost', route: '/#/activity/usage',
    ready: async (page) => {
      const sources = page.locator('.page-frame:not([hidden])').getByRole('heading', { name: 'Where this comes from' });
      await expect(sources).toBeVisible({ timeout: 30_000 });
      await sources.evaluate((el) => el.closest('.card')?.scrollIntoView({ block: 'center' }));
    },
  },
  {
    name: 'ax-admin-detail-workflow-designer', route: '/#/agents/workflows',
    ready: async (page) => {
      const row = page.getByRole('row').filter({ hasText: 'e2e-release' }).first();
      await row.getByRole('button', { name: /^(Edit|Open)/ }).first().click();
    },
  },
  {
    name: 'ax-admin-detail-run', route: '/#/agents/runs',
    ready: async (page) => {
      const row = page.getByRole('table', { name: 'Runs' }).getByRole('row').filter({ hasText: 'completed' }).first();
      await row.getByRole('button', { name: /^Open/ }).first().click();
    },
  },
  {
    name: 'ax-admin-detail-schedule', route: '/#/agents/schedules',
    ready: async (page) => {
      const row = page.getByRole('table', { name: 'Schedules' }).getByRole('row').filter({ hasText: 'e2e-nightly' });
      await row.getByRole('button', { name: /^Open/ }).first().click();
    },
  },
  {
    // Settings → Sign-ins: the list, the address a client signs in at and why it can stay empty.
    name: 'ax-admin-detail-sign-ins', route: '/#/system/settings',
    ready: async (page) => {
      await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Sign-ins', exact: true }).click();
      const panel = page.getByRole('region', { name: 'Sign-ins', exact: true });
      await expect(panel.getByTestId('sign-ins-address')).toBeVisible();
      await panel.evaluate((el) => el.scrollIntoView({ block: 'start' }));
    },
  },
  {
    // Settings → Global policy, with one rule in it so the list has something to show.
    name: 'ax-admin-detail-global-policy', route: '/#/system/settings',
    ready: async (page) => {
      await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Global policy', exact: true }).click();
      const panel = page.getByRole('region', { name: 'Global policy' });
      await expect(panel.getByTestId('global-policy-summary')).toBeVisible();
      // Show the section from its heading: creating the rule leaves the page scrolled down.
      const top = () => panel.evaluate((el) => el.scrollIntoView({ block: 'start' }));
      if (await panel.getByRole('row', { name: /money-in-cents/ }).count()) return top();
      await panel.getByRole('button', { name: 'New global rule' }).click();
      const editor = panel.getByTestId('global-policy-editor');
      await editor.getByLabel('Id').fill('money-in-cents');
      await editor.getByLabel('Text').fill('Store money in cents, never in floating point euros.');
      await editor.getByLabel('Always apply, whatever the prompt or file').check();
      await editor.getByRole('button', { name: 'Create' }).click();
      await page.getByRole('dialog', { name: 'Create the global rule money-in-cents?' }).getByRole('button', { name: 'Create', exact: true }).click();
      await expect(panel.getByRole('row', { name: /money-in-cents/ })).toBeVisible();
      await expect(page.locator('.toast, [role=status]').filter({ hasText: 'Created the global rule' })).toHaveCount(0, { timeout: 15_000 }).catch(() => undefined);
      await top();
    },
  },
  {
    // Settings → Global policy, at its managers: who besides the owners may change global items.
    name: 'ax-admin-detail-global-policy-managers', route: '/#/system/settings',
    ready: async (page) => {
      await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Global policy', exact: true }).click();
      const panel = page.getByRole('region', { name: 'Global policy' });
      await expect(panel.getByTestId('global-policy-summary')).toBeVisible();
      // Two members: one appointed as manager the way an owner does it, one left as a candidate.
      if (!(await panel.getByText('Gia Global').count())) {
        await addMembers(page, ['Gia Global', 'Rik Reviewer']);
        await page.reload();
        await settled(page);
        await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Global policy', exact: true }).click();
        await panel.getByLabel('Appoint a member').selectOption({ label: 'Gia Global (member)' });
        await panel.getByRole('button', { name: 'Appoint as manager' }).click();
        await page.getByRole('dialog', { name: 'Appoint Gia Global as global policy manager?' }).getByRole('button', { name: 'Appoint', exact: true }).click();
        await expect(panel.getByRole('row', { name: /Gia Global/ })).toBeVisible();
        await expect(page.locator('.toast, [role=status]').filter({ hasText: /is now a global policy manager/ })).toHaveCount(0, { timeout: 15_000 }).catch(() => undefined);
      }
      const managers = panel.getByText(/An owner appoints managers below/);
      await managers.evaluate((el) => el.scrollIntoView({ block: 'center' }));
    },
  },
  {
    // Memory → Vault, Clean up: kept memories nobody consulted for months. Sixty old notes are
    // made and dated back, so the list also shows where it grows (infinite scroll).
    name: 'ax-admin-detail-memory-cleanup', route: '/#/memory/vault',
    ready: async (page) => {
      // Sixty `ax remember` calls take longer than one test's default time.
      test.setTimeout(240_000);
      await seedOldMemories();
      await page.reload();
      await settled(page);
      const card = page.getByRole('region', { name: 'Clean up', exact: true });
      await card.getByRole('radio', { name: '365 days' }).click();
      await expect(card.getByTestId('cleanup-list')).toBeVisible({ timeout: 20_000 });
      await card.evaluate((el) => el.scrollIntoView({ block: 'start' }));
    },
  },
  {
    // The same list at its end: the next rows come when it scrolls into view, or with the button.
    name: 'ax-admin-detail-infinite-scroll', route: '/#/memory/vault',
    ready: async (page) => {
      // Without IntersectionObserver the list waits for the button, so the picture shows where it grows.
      await page.addInitScript(() => { Reflect.deleteProperty(window, 'IntersectionObserver'); });
      await page.reload();
      await settled(page);
      const card = page.getByRole('region', { name: 'Clean up', exact: true });
      await card.getByRole('radio', { name: '365 days' }).click();
      const end = card.getByTestId('scroll-end');
      await expect(end).toBeVisible({ timeout: 20_000 });
      await end.evaluate((el) => el.scrollIntoView({ block: 'end' }));
    },
  },
];

/** Adds team members through ax_access, the way Users & roles adds them. */
async function addMembers(page: Page, names: readonly string[]) {
  const headers = { authorization: `Bearer ${ADMIN_KEY}`, accept: 'application/json, text/event-stream' };
  const opened = await page.request.post(ALPHA, {
    headers,
    data: { jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocolVersion: '2025-11-25', capabilities: {}, clientInfo: { name: 'e2e-docs', version: '1' } } },
  });
  const session = opened.headers()['mcp-session-id'] ?? '';
  for (const [i, name] of names.entries()) {
    await page.request.post(ALPHA, {
      headers: { ...headers, 'mcp-session-id': session, 'mcp-protocol-version': '2025-11-25' },
      data: { jsonrpc: '2.0', id: 2 + i, method: 'tools/call', params: { name: 'ax_access', arguments: { action: 'members.add', display_name: name, roles: ['member'] } } },
    });
  }
}

/** Sixty kept notes, dated 400 days back, for the clean-up pictures. Made once. */
async function seedOldMemories() {
  const { openAxDb } = await import('./axDb');
  const db = openAxDb(ALPHA_DIR);
  const have = db.prepare("SELECT COUNT(*) AS n FROM memories WHERE title LIKE 'Old note %'").get() as { n: number };
  db.close();
  if (have.n < 60) {
    for (let i = have.n + 1; i <= 60; i += 1) {
      try { ax('remember', `Old note ${String(i).padStart(2, '0')}: a decision about invoice batch ${i} that nobody asks about any more`, '--kind', 'note'); } catch { /* shown as it is */ }
    }
  }
  const again = openAxDb(ALPHA_DIR);
  const back = Math.floor(Date.now() / 1000) - 400 * 86_400;
  again.prepare("UPDATE memories SET created_at = ?, updated_at = ? WHERE title LIKE 'Old note %'").run(back, back);
  again.close();
}

for (const detail of DETAILS) {
  test(`detail ${detail.name}`, async ({ page }) => {
    test.skip(!!detail.needs && !process.env[detail.needs], `needs ${detail.needs}`);
    await connect(page);
    await page.goto(detail.route);
    await settled(page);
    if (detail.ready) await detail.ready(page);
    await shot(page, detail.name);
  });
}
