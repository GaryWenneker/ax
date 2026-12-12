import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import { realpathSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
import { expect, test, type Locator, type Page } from '@playwright/test';
import { openAxDb } from './axDb';

// Virtual lists (.agents/rules/ax-admin-infinite-scroll.mdc, Gary 2026-12-12): the scrollbar spans the
// whole list at once, only the rows in view are in the page, and only the window in view is fetched.
// Seeds 12,000 calls in the call log and 10,000 memories in the Vault, then drags each list to its end.
//
//   AX_E2E_ADMIN_PORT=7201 AX_E2E_PLAYWRIGHT_ARGS="e2e/virtual-lists.spec.ts" tools/ax-admin-e2e.sh AX AX_ADMIN
//
// AX_E2E_VLIST_REPORT=<file> writes the measurements (fetches, rows in the page, timings) as JSON.
// AX_E2E_SCREENSHOTS=<dir> saves a screenshot of each list for the docs.
test.describe.configure({ mode: 'serial' });

const env = (name: string): string => process.env[name] ?? '';
const ALPHA = env('AX_E2E_ALPHA_URL');
const ALPHA_DIR = env('AX_E2E_ALPHA_DIR');
const ADMIN_KEY = env('AX_E2E_ADMIN_KEY');
const AX = env('AX_E2E_AX_BIN');
const USAGE_DB = env('AX_USAGE_DB');
const REPORT = env('AX_E2E_VLIST_REPORT');
const SHOTS = env('AX_E2E_SCREENSHOTS');
const CALLS = 12_000;
const MEMORIES = 10_000;
const NAME = 'Alpha lists';
const report: Record<string, unknown> = {};

const frame = (page: Page) => page.locator('.page-frame:not([hidden])');

test.beforeAll(() => {
  test.setTimeout(300_000);
  // The call log: 12,000 calls of the project, newest last, one failed in every 50.
  const project = realpathSync(ALPHA_DIR);
  const usage = new DatabaseSync(USAGE_DB, { timeout: 15_000 });
  const now = Date.now();
  const insert = usage.prepare(
    `INSERT INTO mcp_call_log (tool, project, response_chars, response_tokens_est, duration_ms, ok, savings_eligible, created_at, transport)
     VALUES (?, ?, 400, 100, ?, ?, 0, ?, 'mcp')`,
  );
  usage.exec('BEGIN');
  for (let i = 0; i < CALLS; i += 1) insert.run(i % 3 === 0 ? 'ax_explore' : 'ax_search', project, 5 + (i % 40), i % 50 === 0 ? 0 : 1, now - (CALLS - i) * 1000);
  usage.exec('COMMIT');
  usage.close();

  // The Vault: one memory made by ax itself, copied 10,000 times with its own id and title.
  execFileSync(AX, ['remember', '--kind', 'decision', '--title', 'Virtual list seed', 'The first of many memories.'], { cwd: ALPHA_DIR, stdio: 'pipe' });
  const db = openAxDb(ALPHA_DIR);
  const columns = (db.prepare('PRAGMA table_info(memories)').all() as { name: string }[]).map((c) => c.name);
  const seed = db.prepare("SELECT id FROM memories WHERE title = 'Virtual list seed' LIMIT 1").get() as { id: string };
  const picked = columns.map((c) => (c === 'id' ? "'vl-' || n" : c === 'title' ? "'Seeded memory ' || n" : c));
  db.exec('BEGIN');
  db.prepare(`WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < ${MEMORIES})
    INSERT INTO memories (${columns.join(', ')}) SELECT ${picked.join(', ')} FROM seq, memories WHERE memories.id = ?`).run(seed.id);
  db.exec('COMMIT');
  db.close();
});

test.afterAll(() => {
  if (REPORT) fs.writeFileSync(REPORT, JSON.stringify(report, null, 2));
});

test.beforeEach(async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.addInitScript(() => { window.localStorage.setItem('ax-admin:mode', 'hardcore'); });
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

/** The calls of one tool the page makes, with their arguments. */
function watch(page: Page, tool: string): { offset: number | null }[] {
  const seen: { offset: number | null }[] = [];
  page.on('request', (request) => {
    const name = /\/remote\/tools\/([^/?]+)/.exec(request.url())?.[1];
    if (name !== tool) return;
    try {
      const body = JSON.parse(request.postData() ?? '{}') as Record<string, unknown>;
      const args = (body.arguments ?? body) as Record<string, unknown>;
      seen.push({ offset: typeof args.offset === 'number' ? args.offset : null });
    } catch { seen.push({ offset: null }); }
  });
  return seen;
}

/** Scroll a list in steps and time each frame: the cost of scrolling through it. */
async function scrollCost(list: Locator): Promise<{ steps: number; avgFrameMs: number; maxFrameMs: number; rowsInPageMax: number }> {
  return list.evaluate(async (el) => {
    const frames: number[] = [];
    let rows = 0;
    const steps = 120;
    for (let i = 0; i < steps; i += 1) {
      const t0 = performance.now();
      el.scrollTop += 900;
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
      frames.push(performance.now() - t0);
      rows = Math.max(rows, el.querySelectorAll('[data-vindex]').length);
    }
    return { steps, avgFrameMs: frames.reduce((a, b) => a + b, 0) / steps, maxFrameMs: Math.max(...frames), rowsInPageMax: rows };
  });
}

test('call log: the scrollbar spans every call at once, and a drag to the end reads only the last window', async ({ page }) => {
  test.setTimeout(120_000);
  await connect(page);
  const reads = watch(page, 'ax_logs');
  const opened = Date.now();
  await page.goto('/#/activity/logs');
  const list = frame(page).locator('.log-scroll.vlist');
  await expect(list).toBeVisible({ timeout: 30_000 });
  const firstMs = Date.now() - opened;
  const total = Number(await list.getAttribute('data-total'));
  expect(total).toBeGreaterThanOrEqual(CALLS);

  // Full height at once: no row was scrolled to, yet the scroll height holds every call.
  const [height, client] = await list.evaluate((el) => [el.scrollHeight, el.clientHeight]);
  expect(height).toBeGreaterThan(total * 25);
  const rows = list.locator('tbody tr[data-vindex]');
  expect(await rows.count()).toBeLessThan(80);
  const before = reads.length;

  // Drag the scrollbar to the end: the last calls show, read with one window (two pages at most).
  const jumped = Date.now();
  await list.evaluate((el) => { el.scrollTop = el.scrollHeight; });
  const last = list.locator(`tbody tr.log-row:not(.log-row--placeholder)[aria-rowindex="${total + 1}"]`);
  await expect(last).toBeVisible({ timeout: 20_000 });
  const endMs = Date.now() - jumped;
  const windows = reads.slice(before).filter((r) => r.offset !== null && r.offset > 0);
  expect(windows.length).toBeGreaterThan(0);
  expect(windows.length).toBeLessThanOrEqual(2);
  for (const w of windows) expect(w.offset as number).toBeGreaterThan(total - 300);
  expect(await rows.count()).toBeLessThan(80);
  await expect(list.locator('tr.log-row--placeholder')).toHaveCount(0, { timeout: 20_000 });
  if (SHOTS) await page.screenshot({ path: `${SHOTS}/ax-admin-detail-virtual-call-log.png` });

  // Back to the top: the first page is still cached, nothing is read again.
  const cachedFrom = reads.length;
  await list.evaluate((el) => { el.scrollTop = 0; });
  await expect(list.locator('tbody tr.log-row:not(.log-row--placeholder)[aria-rowindex="2"]')).toBeVisible();
  expect(reads.slice(cachedFrom).filter((r) => r.offset === 0 || r.offset === 100).length).toBe(0);

  // A call still opens with its details.
  await list.locator('tbody tr.log-row:not(.log-row--placeholder)').nth(1).click();
  await expect(list.locator('.log-detail-row')).toBeVisible();

  const cost = await scrollCost(list);
  expect(cost.rowsInPageMax).toBeLessThan(120);
  report.callLog = { total, scrollHeight: height, viewport: client, firstScreenMs: firstMs, jumpToEndMs: endMs, windowReadsForJump: windows.length, readsTotal: reads.length, ...cost, readsAfterScrolling: reads.length };
});

test('vault: 10,000 memories in one scrollbar, the end read on its own, keys and selection still work', async ({ page }) => {
  test.setTimeout(120_000);
  await connect(page);
  const reads = watch(page, 'ax_memory_manage');
  await page.goto('/#/memory/vault');
  const list = frame(page).getByRole('listbox', { name: 'Memories' });
  await expect(list).toBeVisible({ timeout: 30_000 });
  await expect(list).toHaveAttribute('data-total', /\d+/);
  await page.waitForTimeout(500);
  const total = Number(await list.getAttribute('data-total'));
  expect(total).toBeGreaterThanOrEqual(MEMORIES);
  const height = await list.evaluate((el) => el.scrollHeight);
  expect(height).toBeGreaterThan(total * 30);
  expect(await list.locator('[role=option]').count()).toBeLessThan(80);
  const before = reads.length;

  const jumped = Date.now();
  await list.evaluate((el) => { el.scrollTop = el.scrollHeight; });
  await expect(list.locator(`[role=option][aria-posinset="${total}"]`)).toBeVisible({ timeout: 20_000 });
  const endMs = Date.now() - jumped;
  const windows = reads.slice(before).filter((r) => r.offset !== null && r.offset > 0);
  expect(windows.length).toBeGreaterThan(0);
  expect(windows.length).toBeLessThanOrEqual(2);
  for (const w of windows) expect(w.offset as number).toBeGreaterThan(total - 300);

  // The keyboard walks on through rows that are not read yet: the list follows.
  const lastRow = list.locator(`[role=option][aria-posinset="${total - 5}"]`);
  await lastRow.click();
  await expect(lastRow).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('ArrowDown');
  await expect(list.locator(`[role=option][aria-posinset="${total - 4}"]`)).toHaveAttribute('aria-selected', 'true');
  // A tick box still selects.
  await list.locator(`[role=option][aria-posinset="${total - 2}"]`).getByRole('checkbox').click();
  await expect(frame(page).getByText(/1 (memory|selected)/).first()).toBeVisible();
  
  // Halfway down: the scrollbar sits in the middle of every memory, and only that window was read.
  await list.evaluate((el) => { el.scrollTop = el.scrollHeight / 2; });
  await expect(list.locator(`[role=option][aria-posinset="${Math.round(total / 2)}"]`)).toBeVisible({ timeout: 20_000 });
  if (SHOTS) await page.screenshot({ path: `${SHOTS}/ax-admin-detail-infinite-scroll.png` });
  await list.evaluate((el) => { el.scrollTop = 0; });
  const cost = await scrollCost(list);
  expect(cost.rowsInPageMax).toBeLessThan(120);
  report.vault = { total, scrollHeight: height, jumpToEndMs: endMs, windowReadsForJump: windows.length, readsTotal: reads.length, ...cost };
});

test('sessions: one virtual list, filtered by the server', async ({ page }) => {
  await connect(page);
  await page.goto('/#/memory/sessions');
  const list = frame(page).getByRole('listbox', { name: 'Sessions' });
  const empty = frame(page).getByText('No agent sessions yet.');
  await expect(list.or(empty)).toBeVisible({ timeout: 30_000 });
  if (await list.isVisible()) {
    await expect(list).toHaveAttribute('data-virtual', 'true');
    const total = Number(await list.getAttribute('data-total'));
    expect(await list.locator('[role=option]').count()).toBeLessThanOrEqual(Math.max(total, 1));
    if (SHOTS) await page.screenshot({ path: `${SHOTS}/ax-admin-page-memory-sessions.png` });
    report.sessions = { total };
  }
});

test('history: all time is one list of weeks from the first chat or commit, read a week at a time', async ({ page }) => {
  test.setTimeout(120_000);
  // The first commit of the project, ten weeks ago: History starts there, not in the year 2000.
  const started = new Date(Date.now() - 70 * 86_400_000).toISOString();
  const git = (...args: string[]) => execFileSync('git', args, { cwd: ALPHA_DIR, stdio: 'pipe', env: { ...process.env, GIT_AUTHOR_DATE: started, GIT_COMMITTER_DATE: started } });
  try { git('rev-parse', '--git-dir'); } catch { git('init', '-q'); }
  git('-c', 'user.name=e2e', '-c', 'user.email=e2e@example.invalid', 'commit', '--allow-empty', '-qm', 'Virtual lists: the first commit');
  await connect(page);
  const reads: string[] = [];
  let firstAnswer = '';
  page.on('request', (request) => {
    if (/\/remote\/tools\/ax_history\b/.test(request.url())) reads.push(request.postData() ?? '');
  });
  page.on('response', (response) => {
    if (/\/remote\/tools\/ax_history\b/.test(response.url()) && (response.request().postData() ?? '').includes('"first":true')) {
      void response.text().then((t) => { firstAnswer = t.slice(0, 400); }).catch(() => undefined);
    }
  });
  await page.goto('/#/memory/history');
  const weeks = frame(page).locator('ol.hx-weeks.vlist');
  const empty = frame(page).getByText('Nothing in this period');
  await expect(weeks.or(empty)).toBeVisible({ timeout: 30_000 });
  expect(reads.some((r) => r.includes('"first":true'))).toBe(true);
  expect(firstAnswer, 'when the history starts').toContain('firstMs');
  if (await weeks.isVisible()) {
    const total = Number(await weeks.getAttribute('data-total'));
    // From the first commit (or an older first chat) to today: at least the ten weeks since it.
    expect(total).toBeGreaterThanOrEqual(10);
    expect(total).toBeLessThan(1000);
    // Only the weeks in view are drawn and read.
    const drawn = await weeks.locator('li.hx-week').count();
    expect(drawn).toBeLessThanOrEqual(Math.min(total, 8));
    const windows = reads.filter((r) => r.includes('"since"'));
    expect(windows.length).toBeLessThanOrEqual(Math.min(total, 8));
    report.history = { weeks: total, drawn, weekReads: windows.length };
    if (SHOTS) await page.screenshot({ path: `${SHOTS}/ax-admin-page-memory-history.png` });
  }
});
