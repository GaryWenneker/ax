import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { expect, test, type Page, type Route } from '@playwright/test';

// The orchestration pages (docs/specs/agent-orchestration-overhaul/SPEC-07.md).
// Run on its own: AX_E2E_PLAYWRIGHT_ARGS="e2e/orchestration.spec.ts" tools/ax-admin-e2e.sh AX AX_ADMIN
// It turns the module on for alpha through the headless ax and seeds one agent.
test.describe.configure({ mode: 'serial' });

const env = (name: string): string => {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is not set; run tools/ax-admin-e2e.sh`);
  return value;
};
const ALPHA = env('AX_E2E_ALPHA_URL');
const ALPHA_DIR = env('AX_E2E_ALPHA_DIR');
const ADMIN_KEY = env('AX_E2E_ADMIN_KEY');
const AX = env('AX_E2E_AX_BIN');
const TOOL = /\/remote\/tools\/ax_orchestration$/;

/** The headless ax, run in alpha (HOME is the harness's own). */
const ax = (...args: string[]) => execFileSync(AX, args, { cwd: ALPHA_DIR, stdio: 'pipe' }).toString();

const nav = (page: Page) => page.getByRole('navigation', { name: 'Main navigation' });
const actionOf = (route: Route): string => String((route.request().postDataJSON() as { arguments?: { action?: unknown } }).arguments?.action ?? '');

test.beforeAll(() => {
  ax('settings', 'set', 'orchestration.enabled=true');
  // An enabled agent that can be started; with no vendor its run is refused
  // by the service, which is fine: the story counts the calls.
  ax('agent', 'install', 'code-reviewer', '--id', 'e2e-runner');
  ax('agent', 'enable', 'e2e-runner');
});

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => window.localStorage.setItem('ax-admin:mode', 'hardcore'));
});

async function connectAdmin(page: Page) {
  await page.goto('/');
  const fresh = page.getByTestId('connect-screen');
  await expect(fresh.or(nav(page))).toBeVisible();
  if (await page.getByTestId('active-name').filter({ hasText: /^Alpha orchestration$/ }).count()) return;
  if (!(await fresh.isVisible())) {
    await page.getByRole('button', { name: 'Connections', exact: true }).click();
    await page.getByRole('dialog', { name: 'Connections' }).getByRole('button', { name: 'Add connection' }).click();
  }
  await page.getByLabel('Address').fill(ALPHA);
  await page.getByRole('textbox', { name: 'API key' }).fill(ADMIN_KEY);
  await page.getByLabel(/^Name/).fill('Alpha orchestration');
  if (await fresh.isVisible()) {
    await page.getByRole('button', { name: 'Connect', exact: true }).click();
  } else {
    await page.getByRole('button', { name: 'Save and connect' }).click();
    // Escape before the save has landed cancels it: first the list shows the new connection as active.
    await expect(page.getByRole('dialog', { name: 'Connections' }).getByRole('option', { name: /Alpha orchestration/ })).toContainText('active', { timeout: 15_000 });
    // The list closes with Escape once the save has landed; wait for it, so no story starts behind it.
    // The overlay is checked, not the dialog's name: the dialog's title changes between its views.
    const overlay = page.locator('.dialog-overlay');
    await expect(async () => {
      if (await overlay.count()) await page.keyboard.press('Escape');
      await expect(overlay).toHaveCount(0, { timeout: 1_000 });
    }).toPass({ timeout: 10_000 });
  }
  await expect(page.getByTestId('active-name')).toHaveText('Alpha orchestration');
}

test('07-01: a refused list shows the server text and Try again, never the empty text', async ({ page }) => {
  await connectAdmin(page);
  let refuse = true;
  await page.route(TOOL, async (route) => {
    if (refuse && actionOf(route) === 'runs') {
      await route.fulfill({ json: { text: 'orchestration: e2e refusal of the runs', structuredContent: null, isError: true } });
    } else {
      await route.continue();
    }
  });
  await page.goto('/#/agents/runs');
  const runs = page.getByRole('main');
  await expect(runs.getByRole('alert').filter({ hasText: 'e2e refusal of the runs' })).toBeVisible();
  await expect(runs.getByText('No runs yet', { exact: true })).toHaveCount(0);
  // Retry asks again; with the refusal gone the list (empty here) is shown.
  refuse = false;
  await runs.getByRole('button', { name: 'Try again' }).click();
  await expect(runs.getByText('e2e refusal of the runs')).toHaveCount(0);
  await expect(runs.getByText('No runs yet', { exact: true })).toBeVisible();
});

test('07-01: a refused overview and run detail show their error, not nothing', async ({ page }) => {
  await connectAdmin(page);
  await page.route(TOOL, async (route) => {
    if (actionOf(route) === 'overview') {
      await route.fulfill({ json: { text: 'orchestration: e2e refusal of the overview', structuredContent: null, isError: true } });
    } else {
      await route.continue();
    }
  });
  await page.goto('/#/agents/overview');
  await expect(page.getByRole('alert').filter({ hasText: 'e2e refusal of the overview' })).toBeVisible();
  await expect(page.getByText('Can runs execute?')).toHaveCount(0);
});

test('07-04: a double-click on Run starts one run; switching off asks first and shows busy', async ({ page }) => {
  await connectAdmin(page);
  let starts = 0;
  let offs = 0;
  const prompts: unknown[] = [];
  await page.route(TOOL, async (route) => {
    if (actionOf(route) === 'runStart') {
      starts += 1;
      // Keep the call in flight long enough for the second click to land.
      prompts.push((route.request().postDataJSON() as { arguments?: { prompt?: unknown } }).arguments?.prompt);
      await new Promise((resolve) => setTimeout(resolve, 800));
    }
    await route.continue();
  });
  await page.route(/\/remote\/tools\/ax_policy_manage$/, async (route) => {
    const args = (route.request().postDataJSON() as { arguments?: { action?: unknown; enabled?: unknown } }).arguments ?? {};
    if (args.action === 'set_enabled' && args.enabled === false) {
      offs += 1;
      await new Promise((resolve) => setTimeout(resolve, 800));
      await route.fulfill({ json: { text: 'policy: e2e refusal of switching off', structuredContent: null, isError: true } });
    } else {
      await route.continue();
    }
  });
  await page.goto('/#/shared/agents/e2e-runner');
  await page.getByRole('radiogroup', { name: 'Agent' }).getByRole('radio', { name: 'Run' }).click();
  // Run asks first, for the prompt (AOO-07-05); nothing starts until the form is sent.
  await page.getByRole('button', { name: 'Run e2e-runner' }).click();
  const form = page.getByRole('dialog', { name: 'Run e2e-runner' });
  await form.getByRole('textbox', { name: 'Prompt' }).fill('e2e prompt');
  expect(starts).toBe(0);
  // The template has no grants: Start waits until what claude does not enforce is accepted (SPEC-08 U9).
  const run = form.getByRole('button', { name: 'Run', exact: true });
  await expect(run).toBeDisabled();
  await form.getByRole('checkbox', { name: /^Run although/ }).check();
  await expect(run).toBeEnabled();
  await run.dblclick();
  // One run starts; the dialog shows it instead of the form.
  await expect(form.getByRole('region', { name: 'The started run' })).toBeVisible({ timeout: 10_000 });
  expect(starts).toBe(1);
  expect(prompts).toEqual(['e2e prompt']);
  await form.getByRole('button', { name: 'Done' }).click();
  await expect(form).toHaveCount(0);

  await page.getByRole('switch', { name: 'e2e-runner on' }).click();
  const ask = page.getByRole('dialog', { name: 'Switch e2e-runner off?' });
  await expect(ask).toBeVisible();
  expect(offs).toBe(0);
  await ask.getByRole('button', { name: 'Switch off' }).click();
  await expect(ask.getByRole('button', { name: 'Working…' })).toBeDisabled();
  // The refusal is said, the switch goes back, and no success is shown.
  await expect(page.getByText('e2e refusal of switching off')).toBeVisible();
  await expect(page.getByRole('switch', { name: 'e2e-runner on' })).toBeVisible();
  await expect(page.getByText(/e2e-runner is off/)).toHaveCount(0);
  expect(offs).toBe(1);
});

test('07-02: one Agents page under Policy with Definition, Run, Schedules, History and Logs', async ({ page }) => {
  await connectAdmin(page);
  // The old address leads to the one page; the Orchestration group has no Agents entry.
  await page.goto('/#/agents/list');
  await expect(page).toHaveURL(/#\/shared\/agents/);
  await expect(nav(page).getByRole('link', { name: 'Agents' })).toHaveCount(1);
  await page.goto('/#/shared/agents/e2e-runner');
  const tabs = page.getByRole('radiogroup', { name: 'Agent' });
  await expect(tabs.getByRole('radio')).toHaveText(['Definition', 'Run', 'Schedules', 'History', 'Logs']);
  // Definition: the text, and the source with its fields.
  await page.getByRole('button', { name: 'Show source' }).click();
  await expect(page.getByLabel('Source')).toContainText('name: e2e-runner');
  // Run: what it runs with.
  await tabs.getByRole('radio', { name: 'Run' }).click();
  await expect(page.getByRole('heading', { name: 'What it runs with' })).toBeVisible();
  // One editor (SPEC-08 U1): the run settings are edited with the rest, from Definition.
  await expect(page.getByRole('button', { name: 'Edit run settings' })).toHaveCount(0);
  // Schedules: none yet, and a new one is offered for this agent.
  await tabs.getByRole('radio', { name: 'Schedules' }).click();
  await expect(page.getByText('No schedules for e2e-runner. New schedules are paused.')).toBeVisible();
  await expect(page.getByRole('button', { name: 'New schedule' })).toBeVisible();
  // History: the stored versions.
  await tabs.getByRole('radio', { name: 'History' }).click();
  await expect(page.getByRole('table', { name: 'Versions of e2e-runner' }).getByRole('row').nth(1)).toBeVisible();
  // Logs: the agent's runs, asked for by agent, with the detail in a drawer. No vendor runs in
  // this harness (a real runtime could cost money), so the runs are given here.
  const asked: unknown[] = [];
  await page.route(TOOL, async (route) => {
    const args = (route.request().postDataJSON() as { arguments?: Record<string, unknown> }).arguments ?? {};
    if (args.action === 'runs') {
      asked.push(args.id);
      await route.fulfill({ json: { text: '1 run', structuredContent: { runs: [{ id: 'e2e-run-0001', agentId: 'e2e-runner', state: 'failed', triggerKind: 'manual', attempt: 1, createdAt: 1_700_000_000_000, startedAt: 1_700_000_000_000, endedAt: 1_700_000_002_000, costUsd: null, costKind: 'unknown', error: 'e2e: no runtime' }] }, isError: false } });
    } else if (args.action === 'run') {
      await route.fulfill({ json: { text: 'run', structuredContent: { events: [{ seq: 1, at: 1_700_000_000_000, to: 'failed', message: 'e2e: no runtime' }], logs: [{ seq: 1, text: 'e2e log line' }] }, isError: false } });
    } else {
      await route.continue();
    }
  });
  await tabs.getByRole('radio', { name: 'Logs' }).click();
  const runs = page.getByRole('table', { name: 'Runs of e2e-runner' });
  await expect(runs.getByRole('row').nth(1)).toBeVisible();
  await expect(runs).toContainText('e2e: no runtime');
  expect(asked).toEqual(['e2e-runner']);
  await runs.getByRole('button', { name: 'Open run e2e-run-' }).click();
  await expect(page.getByRole('dialog').getByLabel('Output')).toHaveText('e2e log line');
});

test('07-02: a global agent is listed, can be read, and offers no change', async ({ page }) => {
  ax('agent', 'install', 'code-reviewer', '--global', '--id', 'e2e-global');
  await connectAdmin(page);
  await page.goto('/#/shared/agents');
  await page.getByRole('list', { name: 'Global agents' }).getByRole('button', { name: /^e2e-global\b/ }).click();
  await expect(page.getByRole('heading', { name: 'e2e-global' })).toBeVisible();
  await expect(page.getByLabel('Source')).toContainText('"id": "e2e-global"');
  await page.getByRole('radiogroup', { name: 'Agent' }).getByRole('radio', { name: 'Run' }).click();
  await expect(page.getByText('Global agents are changed on the machine (ax agent …). From here they can be read and run.').first()).toBeVisible();
  await expect(page.getByRole('button', { name: /^(Edit|Delete)$/ })).toHaveCount(0);
});

/** 30 runs of two agents, newest last, for the table stories. */
const fakeRuns = () => ({
  runs: Array.from({ length: 30 }, (_, i) => ({
    id: `run-${String(i).padStart(2, '0')}-0000-0000`, agentId: i % 3 === 0 ? 'alpha-agent' : 'beta-agent',
    state: i % 5 === 0 ? 'failed' : 'succeeded', triggerKind: 'manual', vendor: 'claude', attempt: 1,
    createdAt: 1_700_000_000_000 + i * 60_000, startedAt: 1_700_000_000_000 + i * 60_000, endedAt: 1_700_000_000_000 + i * 61_000,
    costUsd: null, costKind: 'unknown', error: i % 5 === 0 ? `e2e reason ${i}` : null,
  })),
});

test('07-07: the runs table sorts, searches, filters, pages and opens a run in a drawer', async ({ page }) => {
  await connectAdmin(page);
  // SPEC-11 U6: the filters and the search go to the server; this stand-in applies them as the server does.
  const asked: Record<string, unknown>[] = [];
  await page.route(TOOL, async (route) => {
    const action = actionOf(route);
    if (action === 'runs') {
      const args = (route.request().postDataJSON() as { arguments?: Record<string, unknown> }).arguments ?? {};
      asked.push(args);
      const all = fakeRuns();
      const runs = all.runs.filter((run) => (args.id === undefined || run.agentId === args.id)
        && (args.query === undefined || [run.id, run.agentId, run.error ?? ''].some((field) => field.toLowerCase().includes(String(args.query).toLowerCase()))));
      await route.fulfill({ json: { text: `${runs.length} runs`, structuredContent: { ...all, runs, nextCursor: null }, isError: false } });
    }
    else if (action === 'run') await route.fulfill({ json: { text: 'run', structuredContent: { events: [{ seq: 1, at: 1_700_000_000_000, to: 'failed', message: 'e2e detail event' }], logs: [{ seq: 1, text: 'e2e output line' }] }, isError: false } });
    else await route.continue();
  });
  await page.goto('/#/agents/runs');
  const table = page.getByRole('table', { name: 'Runs' });
  await expect(table).toBeVisible();
  // 25 per page, newest first.
  await expect(page.getByText('1–25 of 30 runs')).toBeVisible();
  await expect(table.getByRole('row')).toHaveCount(26);
  await expect(table.getByRole('columnheader', { name: /Started/ })).toHaveAttribute('aria-sort', 'descending');
  // The rest comes when the end of the table is scrolled into view; there are no pages to turn.
  await expect(page.getByRole('button', { name: 'Next' })).toHaveCount(0);
  await page.getByTestId('scroll-end').scrollIntoViewIfNeeded();
  await expect(page.getByText('1–30 of 30 runs')).toBeVisible();
  await expect(table.getByRole('row')).toHaveCount(31);
  await expect(page.getByTestId('scroll-end')).toHaveCount(0);
  // Filter on the server: only alpha-agent (i % 3 === 0: 10 runs); new filters start at page 1.
  const filters = page.getByRole('form', { name: 'Run filters' });
  await filters.getByLabel('Agent', { exact: true }).fill('alpha-agent');
  await filters.getByRole('button', { name: 'Apply filters' }).click();
  await expect(page.getByText('1–10 of 10 runs')).toBeVisible();
  expect(asked.at(-1)).toMatchObject({ action: 'runs', id: 'alpha-agent' });
  // Search the id, agent and reason, also on the server.
  await filters.getByLabel('Search id, agent or reason').fill('e2e reason 15');
  await filters.getByRole('button', { name: 'Apply filters' }).click();
  await expect(page.getByText('1–1 of 1 runs')).toBeVisible();
  expect(asked.at(-1)).toMatchObject({ id: 'alpha-agent', query: 'e2e reason 15' });
  await filters.getByLabel('Search id, agent or reason').fill('nothing like this');
  await filters.getByRole('button', { name: 'Apply filters' }).click();
  await expect(page.getByRole('main').getByText('No runs match these filters.')).toBeVisible();
  await filters.getByRole('button', { name: 'Clear filters' }).click();
  await expect(page.getByText('1–25 of 30 runs')).toBeVisible();
  // Sort by seconds ascending: the first row is run 00.
  await table.getByRole('button', { name: /^Seconds/ }).click();
  await expect(table.getByRole('columnheader', { name: /Seconds/ })).toHaveAttribute('aria-sort', 'ascending');
  await page.getByRole('button', { name: 'Open run run-00-0 of alpha-agent' }).click();
  const drawer = page.getByRole('dialog', { name: 'run run-00-0 of alpha-agent' });
  await expect(drawer.getByText('e2e output line')).toBeVisible();
  await expect(drawer.getByText(/e2e detail event/)).toBeVisible();
});

test('07-07: bulk Cancel asks first and names how many active runs it stops', async ({ page }) => {
  await connectAdmin(page);
  const cancels: string[] = [];
  const runs = fakeRuns();
  runs.runs[29]!.state = 'running';
  runs.runs[28]!.state = 'queued';
  await page.route(TOOL, async (route) => {
    const action = actionOf(route);
    if (action === 'runs') await route.fulfill({ json: { text: 'runs', structuredContent: runs, isError: false } });
    else if (action === 'runCancel') {
      cancels.push(String((route.request().postDataJSON() as { arguments?: { id?: unknown } }).arguments?.id));
      await route.fulfill({ json: { text: 'Run cancelled', structuredContent: {}, isError: false } });
    } else await route.continue();
  });
  await page.goto('/#/agents/runs');
  await page.getByRole('checkbox', { name: 'Select run run-29-0 of beta-agent' }).check();
  await page.getByRole('checkbox', { name: 'Select run run-28-0 of beta-agent' }).check();
  await page.getByRole('checkbox', { name: 'Select run run-27-0 of alpha-agent' }).check();
  await page.getByRole('toolbar', { name: 'Actions for selected runs' }).getByRole('button', { name: 'Cancel' }).click();
  const ask = page.getByRole('dialog', { name: 'Cancel 2 runs?' });
  await expect(ask).toBeVisible();
  expect(cancels).toEqual([]);
  await ask.getByRole('button', { name: 'Cancel the runs' }).click();
  await expect(ask).toHaveCount(0);
  expect(cancels.sort()).toEqual(['run-28-0000-0000', 'run-29-0000-0000']);
});

test('07-11: Budgets checks the form, asks first, stores the limit, and the audit trail shows it', async ({ page }) => {
  await connectAdmin(page);
  await page.goto('/#/agents/budgets');
  await page.getByRole('button', { name: 'Add a limit' }).click();
  const runs = page.getByRole('textbox', { name: 'Runs', exact: true });
  await expect(runs).toBeVisible();
  await runs.fill('2.5');
  await expect(page.getByRole('alert').filter({ hasText: 'Runs is a whole number above 0.' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Add limit' })).toBeDisabled();
  await runs.fill('7');
  await page.getByRole('button', { name: 'Add limit' }).click();
  const ask = page.getByRole('dialog', { name: 'Add the limit project, per UTC day?' });
  await expect(ask.getByText(/Runs: 7/)).toBeVisible();
  await ask.getByRole('button', { name: 'Add limit' }).click();
  await expect(ask).toHaveCount(0);
  // Stored: a fresh load reads it back.
  await page.reload();
  await expect(page.getByRole('table', { name: 'Limits' }).getByRole('row').filter({ hasText: 'project, per UTC day' })).toContainText('7');
  await page.goto('/#/agents/audit');
  const audit = page.getByRole('table', { name: 'Audit trail' });
  await expect(audit.getByRole('row').filter({ hasText: 'budget.set' }).first()).toBeVisible();
});

test('07-11: an emitted event is listed with its source and payload', async ({ page }) => {
  ax('event', 'emit', 'custom.e2e-story', '--source', 'e2e', '--payload', '{"branch":"e2e-main"}');
  await connectAdmin(page);
  await page.goto('/#/agents/events');
  const table = page.getByRole('table', { name: 'Events' });
  const row = table.getByRole('row').filter({ hasText: 'custom.e2e-story' }).first();
  await expect(row).toBeVisible();
  await expect(row).toContainText('e2e-main');
  await row.getByRole('button', { name: /^Open event custom\.e2e-story/ }).click();
  await expect(page.getByRole('dialog').getByLabel('Payload')).toContainText('"branch": "e2e-main"');
});

test('07-12: the overview names the field of each figure and says whether runs can execute', async ({ page }) => {
  await connectAdmin(page);
  await page.goto('/#/agents/overview');
  await expect(page.getByText('Can runs execute?')).toBeVisible();
  for (const field of ['running', 'queued', 'waitingForApproval', 'blocked', 'recentFailures', 'successRate', 'knownCostUsd', 'enabledAgents', 'activeSchedules']) {
    await expect(page.locator(`[data-field="${field}"]`)).toBeVisible();
  }
  for (const field of ['readiness.module', 'readiness.service', 'readiness.runtimes', 'killSwitch']) {
    await expect(page.locator(`[data-field="${field}"]`)).toBeVisible();
  }
  await expect(page.locator('[data-field="readiness.module"]')).toContainText('Orchestration is on');
  // Since 11-C the window names the figures it counts; the others count every run (SPEC-11 U5).
  await expect(page.getByText(/Failures, success rate and cost count the latest \d+ runs/)).toBeVisible();
});

test('07-03: with the module off the run tabs show the off panel and call nothing; the definition still works', async ({ page }) => {
  ax('settings', 'set', 'orchestration.enabled=false');
  try {
    await connectAdmin(page);
    const calls: string[] = [];
    page.on('request', (request) => {
      if (TOOL.test(request.url())) calls.push(String((request.postDataJSON() as { arguments?: { action?: unknown } }).arguments?.action ?? ''));
    });
    await page.goto('/#/shared/agents/e2e-runner');
    await expect(page.getByRole('heading', { name: 'e2e-runner' })).toBeVisible();
    for (const tab of ['Run', 'Schedules', 'History', 'Logs']) {
      await page.getByRole('radiogroup', { name: 'Agent' }).getByRole('radio', { name: tab }).click();
      await expect(page.getByRole('status').filter({ hasText: 'Orchestration is off' })).toBeVisible();
      await expect(page.getByRole('button', { name: /^(Run|New schedule)/ })).toHaveCount(0);
    }
    await page.getByRole('radiogroup', { name: 'Agent' }).getByRole('radio', { name: 'Definition' }).click();
    await page.getByRole('button', { name: 'Show source' }).click();
    await expect(page.getByLabel('Source')).toContainText('name: e2e-runner');
    // A global agent's address says the same on every tab, also Definition, and does not wait forever.
    await page.goto('/#/shared/agents/global:e2e-global');
    await expect(page.getByRole('status').filter({ hasText: 'Orchestration is off' })).toBeVisible();
    // Only the shell's module check reached the orchestration tool.
    expect(calls.filter((action) => action !== 'module')).toEqual([]);
    await expect(page.getByRole('button', { name: 'From a template' })).toHaveCount(0);
  } finally {
    ax('settings', 'set', 'orchestration.enabled=true');
  }
});

// ---- 07-E: editors, start forms, run logs, truthful statuses (SPEC-07 AOO-07-05, -06, -10) ----

/** Store a JSON file in alpha and hand it to the headless ax. */
const axFile = (name: string, body: unknown, ...args: string[]) => {
  const file = path.join(ALPHA_DIR, `${name}.json`);
  fs.writeFileSync(file, JSON.stringify(body));
  return ax(...args, file);
};
const SCHEDULE = { id: 'e2e-sched', agent: 'e2e-runner', trigger: { kind: 'cron', expression: '0 6 * * *' }, timezone: 'Europe/Amsterdam', overlap: 'skip', missed: 'skip', prompt: 'first', maxConcurrent: 2 };
/** Each schedule story stands alone: the schedule is stored when it is not yet. */
const ensureSchedule = () => { if (!ax('schedule', 'list').includes('e2e-sched')) axFile('e2e-sched', SCHEDULE, 'schedule', 'create', '--create'); };
const storedSchedule = () => JSON.parse(ax('schedule', 'show', 'e2e-sched', '--json')) as { schedule: Record<string, unknown>; version: number; enabled: boolean };

test('07-05: an existing schedule opens in the editor, saves a new version, and keeps what the form does not show', async ({ page }) => {
  ensureSchedule();
  const before = storedSchedule().version;
  await connectAdmin(page);
  await page.goto('/#/agents/schedules');
  await page.getByRole('button', { name: 'Edit e2e-sched' }).click();
  const editor = page.getByRole('region', { name: 'Edit e2e-sched' });
  await expect(editor.getByRole('combobox', { name: 'Timezone' })).toHaveValue('Europe/Amsterdam');
  await expect(editor.getByRole('textbox', { name: 'Id' })).toHaveValue('e2e-sched');
  await expect(editor.getByRole('textbox', { name: 'Id' })).toBeDisabled();
  await editor.getByRole('textbox', { name: 'Prompt' }).fill('second');
  await editor.getByRole('button', { name: 'Check and preview' }).click();
  await editor.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText('The schedule was saved.')).toBeVisible();
  const after = storedSchedule();
  expect(after.version).toBe(before + 1);
  expect(after.schedule.prompt).toBe('second');
  expect(after.schedule.maxConcurrent).toBe(2);
  expect(after.schedule.timezone).toBe('Europe/Amsterdam');
});

test('07-05: a new schedule with a taken id says so and keeps the form', async ({ page }) => {
  ensureSchedule();
  const { version } = storedSchedule();
  await connectAdmin(page);
  await page.goto('/#/agents/schedules');
  await page.getByRole('button', { name: 'New schedule' }).click();
  await page.getByRole('textbox', { name: 'Id' }).fill('e2e-sched');
  await page.getByRole('button', { name: 'Check and preview' }).click();
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  const refusal = page.getByRole('alert').filter({ hasText: 'That id is taken' });
  await expect(refusal).toBeVisible();
  await expect(refusal).toContainText('Choose another id.');
  await expect(page.getByRole('textbox', { name: 'Id' })).toHaveValue('e2e-sched');
  expect(storedSchedule().version).toBe(version);
});

test('07-05: a save over a newer version is refused; Reload and compare shows it and the draft survives', async ({ page }) => {
  ensureSchedule();
  await connectAdmin(page);
  await page.goto('/#/agents/schedules');
  await page.getByRole('button', { name: 'Edit e2e-sched' }).click();
  const prompt = page.getByRole('textbox', { name: 'Prompt' });
  const now = storedSchedule();
  await expect(prompt).toHaveValue(String(now.schedule.prompt));
  // Someone else stores a newer version while the editor is open.
  axFile('e2e-sched', { ...now.schedule, prompt: 'from elsewhere' }, 'schedule', 'update', '--based-on', String(now.version));
  await prompt.fill('mine');
  await page.getByRole('button', { name: 'Check and preview' }).click();
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  const refusal = page.getByRole('alert').filter({ hasText: 'A newer version is stored' });
  await expect(refusal).toBeVisible();
  await refusal.getByRole('button', { name: 'Reload and compare' }).click();
  const stored = page.getByRole('region', { name: 'Stored version' });
  await expect(stored.getByRole('heading', { name: `Stored now (v${now.version + 1})` })).toBeVisible();
  await expect(stored).toContainText('from elsewhere');
  await expect(prompt).toHaveValue('mine');
  await stored.getByRole('button', { name: 'Keep my changes' }).click();
  await page.getByRole('button', { name: 'Check and preview' }).click();
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText('The schedule was saved.')).toBeVisible();
  expect(storedSchedule().schedule.prompt).toBe('mine');
});

test('07-06: a schedule says why it does not fire, and the workers say whether a host runs', async ({ page }) => {
  ensureSchedule();
  ax('schedule', 'resume', 'e2e-sched');
  await connectAdmin(page);
  const row = () => page.getByRole('table', { name: 'Schedules' }).getByRole('row').filter({ hasText: 'e2e-sched' });
  // The harness's ax serve hosts the orchestration service: active means it fires, and the workers agree.
  await page.goto('/#/agents/workers');
  await expect(page.locator('[data-field="host"]')).toHaveText('Host: running');
  await page.goto('/#/agents/schedules');
  await expect(row()).toContainText('active');
  await expect(row().getByRole('button', { name: 'Pause e2e-sched' })).toBeVisible();
  // The same schedule, with the service gone or the kill switch on, says it is not running and why.
  let change: (overview: { readiness: Record<string, unknown>; killSwitch: unknown }) => void = () => undefined;
  await page.route(TOOL, async (route) => {
    if (actionOf(route) !== 'overview') return route.continue();
    const real = await route.fetch();
    const body = (await real.json()) as { structuredContent: { readiness: Record<string, unknown>; killSwitch: unknown } };
    change(body.structuredContent);
    await route.fulfill({ json: body });
  });
  change = (overview) => { overview.readiness.service = 'absent'; };
  await page.reload();
  await expect(row()).toContainText('not running: no host');
  change = (overview) => { overview.killSwitch = true; };
  await page.reload();
  await expect(row()).toContainText('not running: kill switch');
  await page.unrouteAll({ behavior: 'wait' });
  ax('schedule', 'pause', 'e2e-sched');
  await page.reload();
  await expect(row()).toContainText('paused');
});

test('07-05: Delete asks first, for a schedule and for a workflow', async ({ page }) => {
  ensureSchedule();
  axFile('e2e-flow', { id: 'e2e-flow', name: 'E2E flow', nodes: [{ id: 'ask', kind: 'approval' }] }, 'workflow', 'create');
  await connectAdmin(page);
  await page.goto('/#/agents/schedules');
  await page.getByRole('button', { name: 'Delete e2e-sched' }).click();
  const ask = page.getByRole('dialog', { name: 'Delete e2e-sched?' });
  await expect(ask).toBeVisible();
  expect(ax('schedule', 'list')).toContain('e2e-sched');
  await ask.getByRole('button', { name: 'Delete' }).click();
  await expect(ask).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Edit e2e-sched' })).toHaveCount(0);
  expect(ax('schedule', 'list')).not.toContain('e2e-sched');

  await page.goto('/#/agents/workflows');
  await page.getByRole('button', { name: 'Delete e2e-flow' }).click();
  const flow = page.getByRole('dialog', { name: 'Delete e2e-flow?' });
  await expect(flow).toBeVisible();
  await flow.getByRole('button', { name: 'Delete' }).click();
  await expect(flow).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Delete e2e-flow' })).toHaveCount(0);
});

test('07-05: Start asks for the input and sends it once', async ({ page }) => {
  axFile('e2e-flow', { id: 'e2e-start', name: 'E2E start', nodes: [{ id: 'ask', kind: 'approval' }] }, 'workflow', 'create');
  await connectAdmin(page);
  const starts: unknown[] = [];
  await page.route(TOOL, async (route) => {
    if (actionOf(route) === 'workflowStart') {
      // SPEC-10 U8: the admin sends `input`, the name MCP and the CLI share; never the older `prompt`.
      const args = (route.request().postDataJSON() as { arguments?: { input?: unknown; prompt?: unknown } }).arguments;
      starts.push({ input: args?.input, prompt: args?.prompt });
      await new Promise((resolve) => setTimeout(resolve, 800));
      await route.fulfill({ json: { text: 'Started', structuredContent: { run: 'e2e-wf-run' }, isError: false } });
    } else await route.continue();
  });
  await page.goto('/#/agents/workflows');
  await page.getByRole('button', { name: 'Start e2e-start' }).click();
  const form = page.getByRole('dialog', { name: 'Start e2e-start' });
  await form.getByRole('textbox', { name: 'Input' }).fill('e2e input');
  expect(starts).toEqual([]);
  await form.getByRole('button', { name: 'Start', exact: true }).dblclick();
  await expect(form).toHaveCount(0);
  expect(starts).toEqual([{ input: 'e2e input', prompt: undefined }]);
});

test('07-10: an open run asks for new log lines only, and stops asking once it finished', async ({ page }) => {
  await connectAdmin(page);
  const asked: unknown[] = [];
  const runAt = (state: string) => ({ id: 'e2e-live-0001', agentId: 'e2e-runner', state, triggerKind: 'manual', attempt: 1, createdAt: 1_700_000_000_000, startedAt: 1_700_000_000_000, endedAt: null, costUsd: null, costKind: 'unknown', error: null });
  await page.route(TOOL, async (route) => {
    const args = (route.request().postDataJSON() as { arguments?: Record<string, unknown> }).arguments ?? {};
    if (args.action === 'runs') {
      await route.fulfill({ json: { text: '1 run', structuredContent: { runs: [runAt('running')] }, isError: false } });
    } else if (args.action === 'run') {
      asked.push(args.afterSeq ?? null);
      const first = asked.length === 1;
      await route.fulfill({ json: { text: 'run', structuredContent: {
        run: runAt(first ? 'running' : 'completed'),
        events: [{ seq: 1, at: 1_700_000_000_000, to: first ? 'running' : 'completed', message: null }],
        logs: first ? [{ seq: 1, text: 'line one' }] : [{ seq: 2, text: 'line two' }],
        afterSeq: first ? 0 : 1,
      }, isError: false } });
    } else await route.continue();
  });
  await page.goto('/#/agents/runs');
  await page.getByRole('button', { name: /^Open run e2e-live/ }).click();
  const output = page.getByRole('dialog').getByLabel('Output');
  await expect(output).toHaveText('line one\nline two', { timeout: 10_000 });
  await expect(page.getByRole('dialog').locator('[data-field="run.state"]')).toContainText('completed');
  // Wait past two more poll periods: no further call once completed.
  await page.waitForTimeout(7_000);
  expect(asked).toEqual([0, 1]);
});

test('07-06: a vendor capability names its source, as a link or as the recorded run', async ({ page }) => {
  await connectAdmin(page);
  await page.route(TOOL, async (route) => {
    if (actionOf(route) !== 'vendors') return route.continue();
    await route.fulfill({ json: { text: 'matrix', structuredContent: { detected: [], matrix: {
      states: ['supported', 'partial', 'export_only', 'runtime_unavailable', 'unsupported', 'not_verified'],
      capabilities: ['headless', 'resume'],
      vendors: [{ id: 'e2e-vendor', name: 'E2E vendor', configuration: 'supported', runtime: 'supported', adapter: true, installed: 'not found',
        capabilities: {
          headless: { state: 'supported', source: 'https://example.com/e2e-docs' },
          resume: { state: 'partial', source: 'run:e2e-run.json#resume' },
        } }],
    } }, isError: false } });
  });
  await page.goto('/#/agents/vendors');
  await page.getByRole('button', { name: /^Open E2E vendor/ }).click();
  const caps = page.getByRole('region', { name: 'Capabilities of E2E vendor' });
  await expect(caps.getByRole('link', { name: 'source: example.com/e2e-docs' })).toHaveAttribute('href', 'https://example.com/e2e-docs');
  await expect(caps.getByText('source: recorded run e2e-run.json#resume')).toBeVisible();
});

// ---- Review round 1 of phase 07 ----

/** Opens the structured agent editor (SPEC-08 U1) from the agent's Definition tab. */
async function openEditor(page: Page, id: string) {
  await page.goto(`/#/shared/agents/${id}`);
  await page.locator('.page-frame:not([hidden]) .detail-card').getByRole('button', { name: 'Edit', exact: true }).click();
  const editor = page.getByRole('dialog', { name: `Edit ${id}` });
  await expect(editor.getByRole('navigation', { name: 'Sections' })).toBeVisible();
  return editor;
}

const POLICY_TOOL = /\/remote\/tools\/ax_policy_manage$/;

test('review 1: the agent editor keeps the version it opened, so a save elsewhere is a conflict, not lost', async ({ page }) => {
  await connectAdmin(page);
  const editor = await openEditor(page, 'e2e-runner');
  // Someone else saves a new version while the editor is open.
  const yaml = ax('agent', 'export', 'e2e-runner').replace(/^description:.*$/m, 'description: from elsewhere');
  fs.writeFileSync(path.join(ALPHA_DIR, 'e2e-runner-elsewhere.yaml'), yaml);
  ax('agent', 'update', 'e2e-runner', path.join(ALPHA_DIR, 'e2e-runner-elsewhere.yaml'));
  // The page refreshes its reads; the editor must not follow them.
  await page.waitForTimeout(12_000);
  await editor.getByLabel(/^Description/).fill('from the browser');
  await editor.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(editor.getByRole('alert').filter({ hasText: 'A newer version is stored' })).toBeVisible();
  expect(ax('agent', 'export', 'e2e-runner')).toContain('description: from elsewhere');
});

test('review 1: when a new run becomes the latest, the Run tab follows it, not the old one', async ({ page }) => {
  await connectAdmin(page);
  let second = false;
  const runRow = (id: string, state: string) => ({ id, agentId: 'e2e-runner', state, triggerKind: 'manual', attempt: 1, createdAt: 1_700_000_000_000, startedAt: 1_700_000_000_000, endedAt: null, costUsd: null, costKind: 'unknown', error: null });
  await page.route(TOOL, async (route) => {
    const args = (route.request().postDataJSON() as { arguments?: Record<string, unknown> }).arguments ?? {};
    if (args.action === 'agent') {
      const real = await route.fetch();
      const body = (await real.json()) as { structuredContent: Record<string, unknown> };
      body.structuredContent.runs = second ? [runRow('e2e-new-0001', 'running'), runRow('e2e-old-0001', 'completed')] : [runRow('e2e-old-0001', 'completed')];
      await route.fulfill({ json: body });
    } else if (args.action === 'run') {
      const old = args.id === 'e2e-old-0001';
      await route.fulfill({ json: { text: 'run', structuredContent: {
        run: runRow(String(args.id), old ? 'completed' : 'running'),
        events: [{ seq: 1, at: 1_700_000_000_000, to: old ? 'completed' : 'running', message: null }],
        logs: Number(args.afterSeq ?? 0) > 0 ? [] : [{ seq: 1, text: old ? 'old run line' : 'new run line' }],
        afterSeq: args.afterSeq ?? 0,
      }, isError: false } });
    } else await route.continue();
  });
  await page.goto('/#/shared/agents/e2e-runner');
  await page.getByRole('radiogroup', { name: 'Agent' }).getByRole('radio', { name: 'Run' }).click();
  const output = page.getByLabel('Output');
  await expect(output).toHaveText('old run line');
  second = true;
  await expect(output).toHaveText('new run line', { timeout: 20_000 });
});

test('review 1: a refused agents read shows its error on New schedule, not an empty form', async ({ page }) => {
  await connectAdmin(page);
  await page.route(TOOL, async (route) => {
    if (actionOf(route) === 'agents') await route.fulfill({ json: { text: 'orchestration: e2e refusal of the agents', structuredContent: null, isError: true } });
    else await route.continue();
  });
  await page.goto('/#/agents/schedules');
  await page.getByRole('button', { name: 'New schedule' }).click();
  await expect(page.getByRole('alert').filter({ hasText: 'e2e refusal of the agents' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Try again' })).toBeVisible();
  await expect(page.getByRole('region', { name: 'New schedule' })).toHaveCount(0);
});

test('review 1 (U2): with no service the lists say they are degraded, and still show their rows', async ({ page }) => {
  await connectAdmin(page);
  ensureSchedule();
  await page.route(TOOL, async (route) => {
    if (actionOf(route) !== 'overview') return route.continue();
    const real = await route.fetch();
    const body = (await real.json()) as { structuredContent: { readiness: Record<string, unknown> } };
    body.structuredContent.readiness.service = 'absent';
    await route.fulfill({ json: body });
  });
  await page.goto('/#/agents/runs');
  await expect(page.getByRole('main').getByRole('status').filter({ hasText: 'The orchestration service does not run here' })).toBeVisible();
  await page.goto('/#/agents/schedules');
  await expect(page.getByRole('main').getByRole('status').filter({ hasText: 'The orchestration service does not run here' })).toBeVisible();
  await expect(page.getByRole('table', { name: 'Schedules' }).getByRole('row', { name: /e2e-sched/ })).toBeVisible();
  await page.goto('/#/agents/workflows');
  await expect(page.getByRole('main').getByRole('status').filter({ hasText: 'The orchestration service does not run here' }).first()).toBeVisible();
});

test('review 7: a refused reload does not open the comparison with the old version as stored', async ({ page }) => {
  await connectAdmin(page);
  const editor = await openEditor(page, 'e2e-runner');
  const yaml = ax('agent', 'export', 'e2e-runner').replace(/^description:.*$/m, 'description: from elsewhere again');
  fs.writeFileSync(path.join(ALPHA_DIR, 'e2e-runner-elsewhere-2.yaml'), yaml);
  ax('agent', 'update', 'e2e-runner', path.join(ALPHA_DIR, 'e2e-runner-elsewhere-2.yaml'));
  const description = editor.getByLabel(/^Description/);
  await description.fill('from the browser again');
  await editor.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(editor.getByRole('alert').filter({ hasText: 'A newer version is stored' })).toBeVisible();
  await page.route(POLICY_TOOL, async (route) => {
    if (actionOf(route) === 'get') await route.fulfill({ json: { text: 'policy: e2e refusal of the reload', structuredContent: null, isError: true } });
    else await route.continue();
  });
  await editor.getByRole('button', { name: 'Reload and compare' }).click();
  await expect(editor.getByRole('alert').filter({ hasText: 'could not be read again' })).toContainText('e2e refusal of the reload');
  await expect(editor.getByRole('region', { name: 'Stored version' })).toHaveCount(0);
  await expect(description).toHaveValue('from the browser again');
});

test('review 8: a save while the schedules read is refused keeps the fields the form does not show', async ({ page }) => {
  ensureSchedule();
  await connectAdmin(page);
  await page.goto('/#/agents/schedules');
  await page.getByRole('button', { name: 'Edit e2e-sched' }).click();
  const prompt = page.getByRole('textbox', { name: 'Prompt' });
  const now = storedSchedule();
  await expect(prompt).toHaveValue(String(now.schedule.prompt));
  await page.route(TOOL, async (route) => {
    if (actionOf(route) === 'schedules') await route.fulfill({ json: { text: 'orchestration: e2e refusal of the schedules', structuredContent: null, isError: true } });
    else await route.continue();
  });
  // The page refreshes the list every 15 seconds; the editor says its read failed.
  await expect(page.getByRole('alert').filter({ hasText: 'could not be read again' })).toContainText('e2e refusal of the schedules', { timeout: 25_000 });
  // No conflict: the save is accepted, and must carry what the form does not show.
  await prompt.fill('saved while refused');
  await page.getByRole('button', { name: 'Check and preview' }).click();
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText('The schedule was saved.')).toBeVisible();
  const after = storedSchedule();
  expect(after.version).toBe(now.version + 1);
  expect(after.schedule.prompt).toBe('saved while refused');
  expect(after.schedule.maxConcurrent).toBe(2);
  expect(after.schedule.timezone).toBe('Europe/Amsterdam');
});

test('review 8: a refused schedule reload opens no comparison, also once the reads work again', async ({ page }) => {
  ensureSchedule();
  await connectAdmin(page);
  await page.goto('/#/agents/schedules');
  await page.getByRole('button', { name: 'Edit e2e-sched' }).click();
  const prompt = page.getByRole('textbox', { name: 'Prompt' });
  const now = storedSchedule();
  await expect(prompt).toHaveValue(String(now.schedule.prompt));
  axFile('e2e-sched', { ...now.schedule, prompt: 'from elsewhere 8' }, 'schedule', 'update', '--based-on', String(now.version));
  await prompt.fill('mine 8');
  await page.getByRole('button', { name: 'Check and preview' }).click();
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  const refusal = page.getByRole('alert').filter({ hasText: 'A newer version is stored' });
  await expect(refusal).toBeVisible();
  let refuse = true;
  await page.route(TOOL, async (route) => {
    if (refuse && actionOf(route) === 'schedules') await route.fulfill({ json: { text: 'orchestration: e2e refusal of the schedules', structuredContent: null, isError: true } });
    else await route.continue();
  });
  await refusal.getByRole('button', { name: 'Reload and compare' }).click();
  const failedLine = page.getByRole('alert').filter({ hasText: 'could not be read again' });
  await expect(failedLine).toContainText('e2e refusal of the schedules');
  // Said above Save, as the guide says.
  expect((await failedLine.boundingBox())!.y).toBeLessThan((await page.getByRole('button', { name: 'Save', exact: true }).boundingBox())!.y);
  await expect(page.getByRole('region', { name: 'Stored version' })).toHaveCount(0);
  // A good read arrives later (the page's Try again): the refused reload still opens nothing.
  refuse = false;
  await page.getByRole('button', { name: 'Try again' }).first().click();
  await expect(failedLine).toHaveCount(0);
  await expect(page.getByRole('region', { name: 'Stored version' })).toHaveCount(0);
  await expect(prompt).toHaveValue('mine 8');
});

test('review 8: a refused workflow reload opens no comparison', async ({ page }) => {
  const flow = { id: 'e2e-flow8', name: 'E2E flow 8', nodes: [{ id: 'ask', kind: 'approval' }] };
  axFile('e2e-flow8', flow, 'workflow', 'create');
  await connectAdmin(page);
  await page.goto('/#/agents/workflows');
  await page.getByRole('button', { name: 'Edit e2e-flow8' }).click();
  const source = page.getByRole('textbox', { name: 'Source' });
  await expect(source).toHaveValue(/e2e-flow8/);
  axFile('e2e-flow8', { ...flow, name: 'From elsewhere 8' }, 'workflow', 'create');
  await source.fill(JSON.stringify({ ...flow, name: 'Mine 8' }, null, 2));
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByRole('alert').filter({ hasText: 'A newer version is stored' })).toBeVisible();
  // Reload reads the stored workflow with workflowShow (review 10-R2 A1): that read is refused.
  let refuse = true;
  await page.route(TOOL, async (route) => {
    if (refuse && actionOf(route) === 'workflowShow') await route.fulfill({ json: { text: 'orchestration: e2e refusal of the workflow', structuredContent: null, isError: true } });
    else await route.continue();
  });
  await page.getByRole('button', { name: 'Reload and compare' }).click();
  const failedLine = page.getByRole('alert').filter({ hasText: 'could not be read again' });
  await expect(failedLine).toContainText('e2e refusal of the workflow');
  expect((await failedLine.boundingBox())!.y).toBeLessThan((await page.getByRole('button', { name: 'Save', exact: true }).boundingBox())!.y);
  await expect(page.getByRole('region', { name: 'Stored version' })).toHaveCount(0);
  // Good reads afterwards (the list refreshes on its own) open nothing by themselves; the draft stays.
  refuse = false;
  await page.waitForTimeout(1_000);
  await expect(page.getByRole('region', { name: 'Stored version' })).toHaveCount(0);
  expect(await source.inputValue()).toContain('Mine 8');
  // Reload again, now read: the comparison opens and the failure is gone.
  await page.getByRole('button', { name: 'Reload and compare' }).click();
  await expect(page.getByRole('region', { name: 'Stored version' })).toContainText('From elsewhere 8');
  await expect(failedLine).toHaveCount(0);
  expect(await source.inputValue()).toContain('Mine 8');
});

test('review 13: a new schedule draft stays when a row action reads the agents again and that read fails', async ({ page }) => {
  ensureSchedule();
  await connectAdmin(page);
  await page.goto('/#/agents/schedules');
  await page.getByRole('button', { name: 'New schedule' }).click();
  const prompt = page.getByRole('textbox', { name: 'Prompt' });
  await prompt.fill('draft 13');
  await page.route(TOOL, async (route) => {
    if (actionOf(route) === 'agents') await route.fulfill({ json: { text: 'orchestration: e2e refusal of the agents', structuredContent: null, isError: true } });
    else await route.continue();
  });
  // A row action refreshes every orchestration read on screen, the agents read too.
  const toggle = page.getByRole('button', { name: /^(Pause|Resume) e2e-sched$/ });
  await toggle.click();
  await expect(page.getByRole('alert').filter({ hasText: 'could not be read again' })).toContainText('e2e refusal of the agents');
  await expect(prompt).toHaveValue('draft 13');
  await page.unroute(TOOL);
  // Put the schedule back as it was.
  await toggle.click();
  await expect(prompt).toHaveValue('draft 13');
});

test('review 14: a new schedule opened with no agents takes an agent from a later list', async ({ page }) => {
  ensureSchedule();
  await connectAdmin(page);
  let none = true;
  await page.route(TOOL, async (route) => {
    if (none && actionOf(route) === 'agents') {
      const answer = await (await route.fetch()).json();
      answer.structuredContent.agents = [];
      await route.fulfill({ json: answer });
    } else {
      await route.continue();
    }
  });
  await page.goto('/#/agents/schedules');
  await page.getByRole('button', { name: 'New schedule' }).click();
  const agent = page.getByRole('combobox', { name: 'Agent', exact: true });
  await expect(agent).toHaveValue('');
  // The agents appear: a row action reads them again.
  none = false;
  const toggle = page.getByRole('button', { name: /^(Pause|Resume) e2e-sched$/ });
  await toggle.click();
  await expect(agent.locator('option', { hasText: 'e2e-runner' })).toHaveCount(1);
  // The select shows what the form holds: no agent yet, so the person can choose one.
  await expect(agent).toHaveValue('');
  await agent.selectOption('e2e-runner');
  await expect(page.getByText('Choose an agent.')).toHaveCount(0);
  await page.unroute(TOOL);
  await toggle.click();
});

// ---- After-phase fix batch of phase 10 ----

test('fix 10-A2: a failed later poll keeps the Runs list, the agent Logs tab and the open run log, says so, and recovers; a failed first read shows the error', async ({ page }) => {
  test.setTimeout(120_000);
  await connectAdmin(page);
  const RUN = 'a-e2e-kept-0001';
  const runAt = (state: string) => ({ id: RUN, agentId: 'e2e-runner', state, triggerKind: 'manual', attempt: 1, createdAt: 1_700_000_000_000, startedAt: 1_700_000_000_000, endedAt: null, costUsd: null, costKind: 'unknown', error: null });
  // How many reads of each kind to refuse next (`agentRuns`: the runs of one agent); `always` refuses every runs read.
  const refuse = { runs: 0, agentRuns: 0, run: 0, always: false };
  let seq = 0;
  await page.route(TOOL, async (route) => {
    const args = (route.request().postDataJSON() as { arguments?: Record<string, unknown> }).arguments ?? {};
    if (args.action === 'runs') {
      const ofAgent = args.id !== undefined;
      if (refuse.always || (ofAgent ? refuse.agentRuns : refuse.runs) > 0) {
        if (ofAgent) refuse.agentRuns = Math.max(0, refuse.agentRuns - 1);
        else refuse.runs = Math.max(0, refuse.runs - 1);
        await route.fulfill({ json: { text: 'orchestration: e2e refusal of the runs', structuredContent: null, isError: true } });
        return;
      }
      await route.fulfill({ json: { text: '1 run', structuredContent: { runs: [runAt('running')] }, isError: false } });
    } else if (args.action === 'run') {
      if (refuse.run > 0) {
        refuse.run -= 1;
        await route.abort('failed');
        return;
      }
      seq += 1;
      await route.fulfill({ json: { text: 'run', structuredContent: {
        run: runAt('running'),
        events: [{ seq: 1, at: 1_700_000_000_000, to: 'running', message: null }],
        logs: [{ seq, text: `line ${seq}` }],
        afterSeq: Number(args.afterSeq ?? 0),
      }, isError: false } });
    } else await route.continue();
  });

  // The Runs list: one refused poll keeps the table, with an alert that says why and when.
  await page.goto('/#/agents/runs');
  const table = page.getByRole('table', { name: 'Runs' });
  await expect(table.getByRole('row').filter({ hasText: 'e2e-runner' })).toHaveCount(1);
  const staleRuns = page.locator('[data-field="stale-read"]').filter({ hasText: 'The runs could not be read again' });
  refuse.runs = 1;
  await expect(staleRuns).toBeVisible({ timeout: 15_000 });
  await expect(staleRuns).toHaveAttribute('role', 'alert');
  await expect(staleRuns).toContainText('e2e refusal of the runs');
  await expect(staleRuns).toContainText('This is the last read, from');
  await expect(table.getByRole('row').filter({ hasText: 'e2e-runner' })).toHaveCount(1);
  await expect(staleRuns).toHaveCount(0, { timeout: 15_000 });

  // The run log: one poll with no answer keeps the state, the events and the lines read so far.
  await page.getByRole('button', { name: /^Open run a-e2e-ke/ }).click();
  const log = page.getByRole('region', { name: /^Run a-e2e-ke/ }).last();
  const output = log.getByLabel('Output');
  await expect(output).toContainText('line 1', { timeout: 10_000 });
  const staleRun = log.locator('[data-field="stale-read"]').filter({ hasText: 'The run could not be read again' });
  refuse.run = 1;
  await expect(staleRun).toBeVisible({ timeout: 15_000 });
  await expect(staleRun).toHaveAttribute('role', 'alert');
  await expect(staleRun).toContainText('This is the last read, from');
  await expect(output).toContainText('line 1');
  await expect(log.locator('[data-field="run.state"]')).toContainText('running');
  await expect(log.getByRole('listitem').filter({ hasText: 'running' })).toHaveCount(1);
  await expect(log.getByRole('button', { name: 'Try again' })).toHaveCount(0);
  // It goes on polling: the next answer clears the alert and adds its line.
  const before = seq;
  await expect(staleRun).toHaveCount(0, { timeout: 15_000 });
  await expect.poll(() => seq, { timeout: 15_000 }).toBeGreaterThan(before);
  await expect(output).toContainText(`line ${before + 1}`);
  await expect(output).toContainText('line 1');

  // The agent's Logs tab: one refused poll keeps its table too.
  await page.goto('/#/shared/agents/e2e-runner');
  await page.getByRole('radiogroup', { name: 'Agent' }).getByRole('radio', { name: 'Logs' }).click();
  const runsOf = page.getByRole('table', { name: 'Runs of e2e-runner' });
  await expect(runsOf.getByRole('row').filter({ hasText: 'running' })).toHaveCount(1);
  // The Runs page stays mounted behind this one and polls too: only the agent's own read is refused.
  const staleOf = page.locator('.page-frame:not([hidden]) [data-field="stale-read"]').filter({ hasText: 'The runs could not be read again' });
  refuse.agentRuns = 1;
  await expect(staleOf).toBeVisible({ timeout: 15_000 });
  await expect(staleOf).toHaveAttribute('role', 'alert');
  await expect(staleOf).toContainText('e2e refusal of the runs');
  await expect(runsOf.getByRole('row').filter({ hasText: 'running' })).toHaveCount(1);
  await expect(staleOf).toHaveCount(0, { timeout: 15_000 });

  // A first read that fails still shows the error and Try again, not an empty list.
  refuse.always = true;
  await page.goto('/#/agents/runs');
  await page.reload();
  const failed = page.getByRole('alert').filter({ hasText: 'The runs could not be read' });
  await expect(failed).toBeVisible({ timeout: 15_000 });
  await expect(failed).toContainText('e2e refusal of the runs');
  await expect(failed.getByRole('button', { name: 'Try again' })).toBeVisible();
  await expect(page.getByRole('table', { name: 'Runs' })).toHaveCount(0);
  refuse.always = false;

  // A first read of a run that fails still shows its error and Try again.
  refuse.run = 1;
  await page.goto(`/#/agents/runs/${encodeURIComponent(`run:${RUN}`)}`);
  const drawer = page.getByRole('dialog', { name: /^Run a-e2e-ke/ });
  const runFailed = drawer.getByRole('alert').filter({ hasText: 'This run could not be read' });
  await expect(runFailed).toBeVisible({ timeout: 15_000 });
  await runFailed.getByRole('button', { name: 'Try again' }).click();
  await expect(drawer.getByLabel('Output')).toContainText('line', { timeout: 10_000 });
  await page.unroute(TOOL);
});
