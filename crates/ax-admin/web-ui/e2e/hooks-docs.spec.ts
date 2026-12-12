import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { expect, test, type Page } from '@playwright/test';

// The documentation pictures of the Agent hooks guide (site/src/content/docs/guides/agent-hooks.md).
// Nothing is seeded into a database: three Claude Code-shaped turns go through the real hook
// commands (`ax prompt-hook`, `ax turn-hook start`, `ax stop-hook`) with the agent's calls in
// between through the CLI, and the plan limits through the real `ax statusline`.
// Run on its own, with a scratch HOME and ax-admin:
//   AX_E2E_ADMIN_PORT=7371 AX_HOOKS_SCREENSHOTS=site/public/screenshots \
//   AX_E2E_PLAYWRIGHT_ARGS="e2e/hooks-docs.spec.ts" tools/ax-admin-e2e.sh AX AX_ADMIN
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
const SHOTS = process.env.AX_HOOKS_SCREENSHOTS ?? '';

const nav = (page: Page) => page.getByRole('navigation', { name: 'Main navigation' });
const frame = (page: Page) => page.locator('.page-frame:not([hidden])');

const TURNS = [
  { session: '3f6b2c1e-8a4d-4e2b-9c71-5d0a1b2c3d4e', prompt: 'How does remote_fixture get its value?', query: 'remote_fixture' },
  { session: '7a1c9e20-4b3f-4d8a-a6e5-2f1b0c9d8e7a', prompt: 'Add a doc comment to remote_fixture and explain the return value', query: 'remote_fixture return value' },
  { session: 'c2d4e6f8-1a3b-4c5d-8e9f-0a1b2c3d4e5f', prompt: 'Which callers depend on remote_fixture?', query: 'callers of remote_fixture' },
];

function ax(args: string[], input = ''): string {
  return execFileSync(AX, args, { cwd: ALPHA_DIR, input, stdio: 'pipe', timeout: 120_000 }).toString();
}

/** One Claude Code turn as the agent runs it: prompt hooks, the agent's calls, the stop hook. */
function hookedTurn(turn: (typeof TURNS)[number], edit: boolean) {
  const payload = (event: string, extra: Record<string, unknown> = {}) =>
    JSON.stringify({ session_id: turn.session, cwd: ALPHA_DIR, hook_event_name: event, ...extra });
  ax(['prompt-hook'], payload('UserPromptSubmit', { prompt: turn.prompt }));
  ax(['turn-hook', 'start'], payload('UserPromptSubmit', { prompt: turn.prompt }));
  // No --session: the CLI joins the turn the hook opened (.ax/turns/current.json), as in a real chat.
  ax(['preflight', '--prompt', turn.prompt]);
  ax(['explore', turn.query]);
  if (edit) {
    const lib = path.join(ALPHA_DIR, 'lib.rs');
    fs.writeFileSync(lib, `/// The fixture value the remote tests expect.\n${fs.readFileSync(lib, 'utf8')}`);
  }
  ax(['stop-hook'], payload('Stop', { stop_hook_active: false, last_assistant_message: edit ? 'Added the doc comment.' : 'Answered from the graph.' }));
}

function statusline(used: number) {
  const reset = Math.floor((Date.now() + 3 * 86_400_000 + 5 * 3_600_000) / 3_600_000) * 3_600;
  return ax(['statusline'], JSON.stringify({
    session_id: TURNS[0]!.session, cwd: ALPHA_DIR, version: '2.1.278',
    model: { id: 'claude-opus-4-7', display_name: 'Opus 4.7' },
    context_window: { context_window_size: 200000, used_percentage: 20, remaining_percentage: 80 },
    rate_limits: { seven_day: { used_percentage: used, resets_at: reset } },
  }));
}

async function connectAdmin(page: Page) {
  await page.goto('/');
  const fresh = page.getByTestId('connect-screen');
  await expect(fresh.or(nav(page))).toBeVisible();
  if (!(await fresh.isVisible())) {
    await page.getByRole('button', { name: 'Connections', exact: true }).click();
    await page.getByRole('dialog', { name: 'Connections' }).getByRole('button', { name: 'Add connection' }).click();
  }
  await page.getByLabel('Address').fill(ALPHA);
  await page.getByRole('textbox', { name: 'API key' }).fill(ADMIN_KEY);
  await page.getByLabel(/^Name/).fill('Hooks demo');
  if (await fresh.isVisible()) {
    await page.getByRole('button', { name: 'Connect', exact: true }).click();
  } else {
    await page.getByRole('button', { name: 'Save and connect' }).click();
    const dialog = page.getByRole('dialog', { name: 'Connections' });
    await expect(dialog.getByRole('option', { selected: true })).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(dialog).toBeHidden();
  }
  await expect(page.getByTestId('active-name')).toHaveText('Hooks demo');
}

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => window.localStorage.setItem('ax-admin:mode', 'pro'));
});

test('agent hooks: sessions, call log, preflight quality and plan limits from real hook runs', async ({ page }) => {
  test.setTimeout(300_000);
  if (!fs.existsSync(path.join(ALPHA_DIR, '.git'))) {
    execFileSync('git', ['init', '-q'], { cwd: ALPHA_DIR });
    execFileSync('git', ['add', '-A'], { cwd: ALPHA_DIR });
    execFileSync('git', ['commit', '-qm', 'hooks docs seed'], { cwd: ALPHA_DIR });
  }
  TURNS.forEach((turn, i) => hookedTurn(turn, i === 1));
  for (const used of [12, 18, 27]) {
    const line = statusline(used);
    expect(line).toMatch(/Opus 4\.7 · ctx 20% · week \d+%/);
  }

  await connectAdmin(page);
  await page.setViewportSize({ width: 1440, height: 900 });

  await page.goto('/#/memory/sessions');
  await expect(frame(page)).toContainText(TURNS[2]!.prompt.slice(0, 20), { timeout: 30_000 });
  if (SHOTS) { await page.waitForTimeout(600); await page.screenshot({ path: path.join(SHOTS, 'ax-admin-hooks-sessions.png') }); }

  await page.goto('/#/activity/logs');
  await expect(frame(page)).toContainText('ax_preflight', { timeout: 30_000 });
  if (SHOTS) { await page.waitForTimeout(600); await page.screenshot({ path: path.join(SHOTS, 'ax-admin-hooks-call-log.png') }); }

  await page.goto('/#/activity/preflight-quality');
  await expect(frame(page)).toContainText('Preflight quality', { timeout: 30_000 });
  if (SHOTS) { await page.waitForTimeout(1500); await page.screenshot({ path: path.join(SHOTS, 'ax-admin-hooks-preflight-quality.png') }); }

  await page.setViewportSize({ width: 1600, height: 1300 });
  await page.goto('/#/activity/usage');
  const limits = frame(page).locator('.usage-a-limits');
  await expect(limits.locator('.limit-row[data-window="seven_day"] .limit-pct')).toHaveText('27%', { timeout: 30_000 });
  if (SHOTS) {
    await page.waitForTimeout(600);
    await limits.screenshot({ path: path.join(SHOTS, 'ax-admin-hooks-plan-limits.png') });
  }
});
