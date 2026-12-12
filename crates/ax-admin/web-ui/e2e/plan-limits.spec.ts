import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { realpathSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
import { expect, test, type Page } from '@playwright/test';

// Plan limits according to Claude on the Usage page. The latest reading goes through the real
// `ax statusline` with a Claude Code 2.1.278-shaped input on stdin (Claude Code sends only the
// seven_day window); older readings are seeded into usage.db, with one reset. The same week in
// ax's tokens comes from seeded transcript usage, and the top thread's title from an `ai-title`
// line in its transcript under the sandbox HOME.
// Run on its own: AX_E2E_PLAYWRIGHT_ARGS="e2e/plan-limits.spec.ts" tools/ax-admin-e2e.sh AX AX_ADMIN
test.describe.configure({ mode: 'serial' });

const env = (name: string): string => {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is not set; run tools/ax-admin-e2e.sh`);
  return value;
};
const ALPHA = env('AX_E2E_ALPHA_URL');
const ALPHA_DIR = env('AX_E2E_ALPHA_DIR');
const ADMIN_KEY = env('AX_E2E_ADMIN_KEY');
const USAGE_DB = env('AX_USAGE_DB');
const AX = env('AX_E2E_AX_BIN');
const HOME = os.homedir();

const nav = (page: Page) => page.getByRole('navigation', { name: 'Main navigation' });
const frame = (page: Page) => page.locator('.page-frame:not([hidden])');

const HOUR = 3_600_000;
const DAY = 24 * HOUR;
const THREAD = '7d0c1e52-7a51-4f0e-9a1c-3b1d2e4f5a60';
const SECOND = '1a2b3c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d';

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => window.localStorage.setItem('ax-admin:mode', 'pro'));
});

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
  await page.getByLabel(/^Name/).fill('Alpha limits');
  if (await fresh.isVisible()) {
    await page.getByRole('button', { name: 'Connect', exact: true }).click();
  } else {
    await page.getByRole('button', { name: 'Save and connect' }).click();
    const dialog = page.getByRole('dialog', { name: 'Connections' });
    await expect(dialog.getByRole('option', { selected: true })).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(dialog).toBeHidden();
  }
  await expect(page.getByTestId('active-name')).toHaveText('Alpha limits');
}

/** The week resets in 3 days and 22 hours, on the hour. */
function weekReset(now: number): number {
  return Math.floor((now + 3 * DAY + 22 * HOUR) / HOUR) * HOUR;
}

function statuslineInput(now: number, sessionId: string, used: number): string {
  return JSON.stringify({
    session_id: sessionId,
    transcript_path: path.join(HOME, '.claude', 'projects', '-e2e', `${sessionId}.jsonl`),
    cwd: ALPHA_DIR,
    model: { id: 'claude-opus-4-7', display_name: 'Opus 4.7' },
    workspace: { current_dir: ALPHA_DIR, project_dir: ALPHA_DIR, added_dirs: [] },
    version: '2.1.278',
    cost: { total_cost_usd: 0.07, total_duration_ms: 7257, total_api_duration_ms: 1528, total_lines_added: 0, total_lines_removed: 0 },
    context_window: { total_input_tokens: 39301, total_output_tokens: 67, context_window_size: 200000, used_percentage: 20, remaining_percentage: 80 },
    exceeds_200k_tokens: false,
    rate_limits: { seven_day: { used_percentage: used, resets_at: Math.floor(weekReset(now) / 1000) } },
  });
}

function seed(now: number) {
  const project = realpathSync(ALPHA_DIR);
  const reset = weekReset(now);
  const db = new DatabaseSync(USAGE_DB, { timeout: 15_000 });
  // The table exists once the server opened usage.db; the CLI below creates it too.
  const insert = db.prepare(
    `INSERT INTO claude_plan_limit (captured_at_ms, window, used_percentage, resets_at_ms, session_id, model_id, model_name, claude_version, context_percentage)
     VALUES (?, 'seven_day', ?, ?, ?, 'claude-opus-4-7', 'Opus 4.7', '2.1.278', 30)`,
  );
  // Last week climbed to 100% and reset 3 days and 2 hours ago; this week is climbing again.
  const lastReset = reset - 7 * DAY;
  for (const [daysBefore, used] of [[6.5, 52], [5, 71], [3.5, 88], [2, 97], [0.5, 100]] as const) insert.run(lastReset - daysBefore * DAY, used, lastReset, SECOND);
  for (const [after, used] of [[0.2, 4], [1, 31], [2, 55], [2.8, 70]] as const) insert.run(lastReset + after * DAY, used, reset, THREAD);
  const usage = db.prepare(
    `INSERT OR IGNORE INTO agent_usage_event (agent, session_id, turn_id, project, provider, model, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, confidence, created_at)
     VALUES ('claude', ?, ?, ?, 'anthropic', 'claude-opus-4-7', ?, ?, ?, ?, 'exact', ?)`,
  );
  for (let i = 0; i < 40; i += 1) usage.run(THREAD, `e2e-limits-${i}`, project, 900, 2_400, 3_100_000, 60_000, now - 2 * DAY + i * HOUR);
  for (let i = 0; i < 12; i += 1) usage.run(`${THREAD}/agent-a1b2c3`, `e2e-limits-sub-${i}`, project, 400, 1_100, 900_000, 30_000, now - DAY + i * HOUR);
  for (let i = 0; i < 15; i += 1) usage.run(SECOND, `e2e-limits-2-${i}`, project, 600, 1_800, 1_200_000, 40_000, now - 3 * DAY + i * HOUR);
  db.close();
  // Claude Code's own title for the first thread.
  const dir = path.join(HOME, '.claude', 'projects', '-e2e-limits');
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, `${THREAD}.jsonl`), [
    JSON.stringify({ type: 'ai-title', aiTitle: 'Draft title', sessionId: THREAD }),
    JSON.stringify({ type: 'ai-title', aiTitle: 'Release ax 2026.7.0', sessionId: THREAD }),
  ].join('\n') + '\n');
}

test('plan limits according to Claude, the same week in ax tokens, and the top threads', async ({ page }) => {
  const now = Date.now();
  // The real command, as Claude Code runs it: it sets the status line, then records a reading.
  const installed = execFileSync(AX, ['statusline', 'install'], { cwd: ALPHA_DIR, stdio: 'pipe' }).toString();
  expect(installed).toContain('settings.json');
  const line = execFileSync(AX, ['statusline'], { cwd: ALPHA_DIR, input: statuslineInput(now, THREAD, 78), stdio: 'pipe' }).toString();
  expect(line).toMatch(/^Opus 4\.7 · ctx 20% · week 78% \(resets /);
  seed(now);

  await connectAdmin(page);
  await page.setViewportSize({ width: 1600, height: 1300 });
  await page.goto('/#/activity/usage');
  const usage = frame(page);
  await expect(usage.getByRole('heading', { name: 'Usage', exact: true })).toBeVisible();

  const limits = usage.locator('.usage-a-limits');
  await expect(limits.getByRole('heading', { name: 'Plan limits (according to Claude)' })).toBeVisible();
  const week = limits.locator('.limit-row[data-window="seven_day"]');
  await expect(week).toContainText('Week', { timeout: 30_000 });
  await expect(week.locator('.limit-pct')).toHaveText('78%');
  await expect(week).toContainText('resets');
  await expect(week.getByRole('img', { name: /Week over 30 days: 10 readings, 1 reset/ })).toBeVisible();
  await expect(limits).toContainText('it sent no 5-hour window');

  const compare = usage.locator('.usage-a-compare');
  await expect(compare.getByRole('region', { name: 'According to Claude' })).toContainText('78%');
  const ax = compare.getByRole('region', { name: 'According to ax' });
  // 40 + 12 + 15 calls; the second thread's calls are 3 days old, still in this week.
  await expect(ax).toContainText('67');
  await expect(compare).toContainText('Why the figures differ');
  await expect(compare).toContainText('Cache reads.');

  const threads = usage.locator('.usage-a-threads');
  const rows = threads.getByRole('listitem');
  await expect(rows.first()).toContainText('Release ax 2026.7.0');
  await expect(rows.first()).toContainText('%');
  await expect(threads).toContainText('Usage ax cannot see: not computable');

  await limits.getByRole('radio', { name: '7d' }).click();
  await expect(week.getByRole('img', { name: /Week over 7 days/ })).toBeVisible();
  await limits.getByRole('radio', { name: '30d' }).click();

  const dir = process.env.AX_E2E_SCREENSHOTS;
  if (dir) {
    await page.waitForTimeout(400);
    // The three cards of the top row.
    const boxes = await Promise.all([limits, compare, threads].map((card) => card.boundingBox()));
    const shown = boxes.filter((b): b is NonNullable<typeof b> => b !== null);
    const x = Math.min(...shown.map((b) => b.x)) - 8;
    const y = Math.min(...shown.map((b) => b.y)) - 8;
    const right = Math.max(...shown.map((b) => b.x + b.width)) + 8;
    const bottom = Math.max(...shown.map((b) => b.y + b.height)) + 8;
    await page.screenshot({ path: `${dir}/ax-admin-detail-usage-limits.png`, clip: { x, y, width: right - x, height: bottom - y } });
  }
});
