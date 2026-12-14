import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import { realpathSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
import { expect, test, type Locator, type Page } from '@playwright/test';
import { openAxDb } from './axDb';

// Virtual lists (.agents/rules/ax-admin-infinite-scroll.mdc, Gary 2026-12-12): the scrollbar spans the
// whole list at once, only the rows in view are in the page, and only the window in view is fetched.
// Seeds 37,500 calls in the call log, 10,000 memories in the Vault and 2,000 sessions, then drags each
// list to its end, also with the mouse on the scrollbar itself.
//
//   AX_E2E_ADMIN_PORT=7201 AX_E2E_PLAYWRIGHT_ARGS="e2e/virtual-lists.spec.ts" tools/ax-admin-e2e.sh AX AX_ADMIN
//
// AX_E2E_VLIST_REPORT=<file> writes the measurements (fetches, rows in the page, timings) as JSON.
// AX_E2E_SCREENSHOTS=<dir> saves a screenshot of each list for the docs.
test.describe.configure({ mode: 'serial' });
// Headless Chromium hides scrollbars by default; these tests drag them, so they are drawn.
test.use({ launchOptions: { ignoreDefaultArgs: ['--hide-scrollbars'] } });

const env = (name: string): string => process.env[name] ?? '';
const ALPHA = env('AX_E2E_ALPHA_URL');
const ALPHA_DIR = env('AX_E2E_ALPHA_DIR');
const ADMIN_KEY = env('AX_E2E_ADMIN_KEY');
const AX = env('AX_E2E_AX_BIN');
const USAGE_DB = env('AX_USAGE_DB');
const REPORT = env('AX_E2E_VLIST_REPORT');
const SHOTS = env('AX_E2E_SCREENSHOTS');
const CALLS = 37_500;
const SESSIONS = 2_000;
const MEMORIES = 10_000;
const NAME = 'Alpha lists';
const report: Record<string, unknown> = {};

const frame = (page: Page) => page.locator('.page-frame:not([hidden])');

test.beforeAll(() => {
  test.setTimeout(300_000);
  // The call log: 37,500 calls of the project, newest last, one failed in every 50.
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
  // The first commit of the project, three years ago: History starts there, not in the year 2000.
  const started = new Date(Date.now() - 3 * 365 * 86_400_000).toISOString();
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
    // From the first commit (or an older first chat) to today: the 156 weeks since it.
    expect(total).toBeGreaterThanOrEqual(156);
    expect(total).toBeLessThan(1000);
    // Only the weeks in view are drawn and read: a screenful (a quiet week is one short line,
    // so up to some thirty), never the 156.
    const drawn = await weeks.locator('li.hx-week').count();
    expect(drawn).toBeLessThanOrEqual(40);
    const windows = reads.filter((r) => r.includes('"since"'));
    expect(windows.length).toBeLessThanOrEqual(40);
    report.history = { weeks: total, drawn, weekReads: windows.length };
    if (SHOTS) await page.screenshot({ path: `${SHOTS}/ax-admin-page-memory-history.png` });
  }
});

/**
 * Drags the scrollbar of `scroller` with the mouse, from its top to past its bottom, in `steps` moves.
 * At every step the thumb must stay under the cursor: the scroll position follows the distance moved
 * at one fixed ratio (within a few px of thumb travel), the height of the list never changes while the
 * thumb is held, and the drag ends at the very end of the list.
 */
async function dragScrollbar(page: Page, scroller: Locator, { steps = 24, measured = false } = {}) {
  await scroller.evaluate((el) => { el.scrollTop = 0; });
  // The list settles first (rows read, measured heights taken in at rest), as before a person grabs it.
  await scroller.evaluate((el) => new Promise<void>((done) => {
    let last = el.scrollHeight;
    let since = performance.now();
    const look = () => {
      if (el.scrollHeight !== last) { last = el.scrollHeight; since = performance.now(); }
      if (performance.now() - since > 800) done(); else setTimeout(look, 50);
    };
    look();
  }));
  const box = await scroller.boundingBox();
  if (!box) throw new Error('the list has no box');
  const geo = await scroller.evaluate((el) => {
    const r = el === document.scrollingElement ? { left: 0, top: 0 } : el.getBoundingClientRect();
    return { left: r.left + el.clientLeft, top: r.top + el.clientTop, cw: el.clientWidth, ch: el.clientHeight, bar: (el as HTMLElement).offsetWidth - el.clientWidth - el.clientLeft * 2, sh: el.scrollHeight };
  });
  expect(geo.bar, 'the list has a scrollbar to drag').toBeGreaterThan(3);
  expect(geo.sh, 'the list is taller than its view').toBeGreaterThan(geo.ch * 4);
  const x = geo.left + geo.cw + geo.bar / 2;
  const y0 = geo.top + 4;
  await page.mouse.move(x, y0);
  await page.mouse.down();
  await page.waitForTimeout(50);
  expect(await scroller.evaluate((el) => el.scrollTop), 'the press landed on the thumb, not the track').toBe(0);
  const track = geo.ch;
  const samples: { dy: number; top: number; height: number }[] = [];
  let prev = 0;
  let slowest = 0;
  for (let i = 1; i <= steps + 2; i += 1) {
    const dy = Math.round((track * i) / steps);
    await page.mouse.move(x, y0 + dy);
    // Read once the browser took in the move: the position has left the last one (or a second
    // passed, at the end of the track) and holds for a frame. How long that took is the lag.
    const [top, height, ms] = await scroller.evaluate((el, last) => new Promise<number[]>((done) => {
      const from = performance.now();
      const look = () => requestAnimationFrame(() => {
        const now = el.scrollTop;
        if (now === last && performance.now() - from < 1000) { look(); return; }
        requestAnimationFrame(() => (el.scrollTop === now ? done([now, el.scrollHeight, performance.now() - from]) : look()));
      });
      look();
    }), prev);
    if (top !== prev) slowest = Math.max(slowest, ms!);
    prev = top!;
    samples.push({ dy, top: top!, height: height! });
  }
  await page.mouse.up();
  const max = geo.sh - geo.ch;
  // The height of the list never changed while the thumb was held.
  expect(new Set(samples.map((s) => s.height)), 'the list kept its height during the drag').toEqual(new Set([geo.sh]));
  // One straight line from cursor to scroll position: the thumb tracks the cursor at every step. The
  // line is fitted through the first and the last step before the end (the browser may start the thumb a
  // few px after the press); every step in between must lie on it, in px of thumb travel.
  // Left out: the first step (the browser takes up the grab) and any step where the thumb meets the
  // end of its track (the position is clamped there).
  // The thumb's track ends one thumb length (at least the browser's 20 px) above the bottom of the
  // view; steps past that are clamped. The first step is left out too (the browser takes up the grab).
  const thumb = Math.max(20, (geo.ch * geo.ch) / geo.sh);
  const trackEnd = geo.ch - thumb - 8;
  const moving = samples.filter((s) => s.top > 0 && s.dy < trackEnd).slice(1);
  const where = `${await scroller.getAttribute('class')}: ${JSON.stringify(samples.map((s) => [s.dy, s.top]))}`;
  expect(moving.length, `steps between the top and the end (${where})`).toBeGreaterThan(steps / 2);
  const a = moving[0]!;
  const z = moving[moving.length - 1]!;
  const ratio = (z.top - a.top) / (z.dy - a.dy);
  expect(ratio).toBeGreaterThan(0);
  let worst = 0;
  for (const s of moving) worst = Math.max(worst, Math.abs((s.top - a.top) / ratio - (s.dy - a.dy)));
  expect(worst, `px between the cursor and the thumb (${where})`).toBeLessThan(3);
  // A drag to the bottom ends at the very end of the list (the browser may place the last few px,
  // less than one px of thumb travel, a frame after the thumb meets the end of its track).
  expect(max - samples[samples.length - 1]!.top, 'px short of the end while the thumb is held').toBeLessThan(Math.max(2, ratio));
  await page.waitForTimeout(500);
  const after = await scroller.evaluate((el) => [el.scrollTop, el.scrollHeight - el.clientHeight]);
  // A list of rows alike keeps its height; one of rows that differ (the weeks of History) takes in
  // the heights it measured once the drag is over, and stays at the end.
  if (!measured) expect(after[1], 'the list kept its height after the drag').toBe(max);
  expect(after[0], 'scrollTop at the end of the drag').toBeGreaterThanOrEqual(after[1]! - 1);
  return { steps: samples.length, slowestStepMs: Math.round(slowest), scrollHeight: geo.sh, pxPerCursorPx: Math.round(ratio * 10) / 10, worstPx: Math.round(worst * 100) / 100, endTop: after[0], endMax: after[1] };
}

test('dragging the scrollbar: the thumb stays under the cursor and reaches the end, on every big list', async ({ page }) => {
  test.setTimeout(240_000);
  // Sessions: 2,000 of the project, registered as ax registers one, so the list has a scrollbar.
  execFileSync(AX, ['preflight', '--prompt', 'Seed the sessions list'], { cwd: ALPHA_DIR, stdio: 'pipe' });
  const usage = new DatabaseSync(USAGE_DB, { timeout: 15_000 });
  const own = usage.prepare('SELECT project_id FROM ax_session ORDER BY updated_at_ms DESC LIMIT 1').get() as { project_id: string } | undefined;
  if (own) {
    const now = Date.now();
    const insert = usage.prepare("INSERT OR IGNORE INTO ax_session (project_id, session_id, status, source, agent, title, origin, created_at_ms, updated_at_ms) VALUES (?, ?, 'completed', 'cli', 'claude', ?, 'registered', ?, ?)");
    usage.exec('BEGIN');
    for (let i = 0; i < SESSIONS; i += 1) insert.run(own.project_id, `vl-session-${i}`, `Seeded session ${i}`, now - (i + 10) * 60_000, now - (i + 10) * 60_000);
    usage.exec('COMMIT');
  }
  usage.close();
  await connect(page);
  const drags: Record<string, unknown> = {};

  await page.goto('/#/activity/logs');
  const log = frame(page).locator('.log-scroll.vlist');
  await expect(log).toBeVisible({ timeout: 30_000 });
  await expect(log.locator('tbody tr.log-row:not(.log-row--placeholder)').first()).toBeVisible();
  const total = Number(await log.getAttribute('data-total'));
  drags.callLog = await dragScrollbar(page, log);
  await expect(log.locator(`tbody tr.log-row:not(.log-row--placeholder)[aria-rowindex="${total + 1}"]`)).toBeVisible({ timeout: 20_000 });

  await page.goto('/#/memory/vault');
  const vault = frame(page).getByRole('listbox', { name: 'Memories' });
  await expect(vault.locator('[role=option]').first()).toBeVisible({ timeout: 30_000 });
  const memories = Number(await vault.getAttribute('data-total'));
  drags.vault = await dragScrollbar(page, vault);
  await expect(vault.locator(`[role=option][aria-posinset="${memories}"]`)).toBeVisible({ timeout: 20_000 });

  await page.goto('/#/memory/sessions');
  const sessions = frame(page).getByRole('listbox', { name: 'Sessions' });
  await expect(sessions.locator('[role=option]').first()).toBeVisible({ timeout: 30_000 });
  const sessionTotal = Number(await sessions.getAttribute('data-total'));
  expect(sessionTotal).toBeGreaterThanOrEqual(SESSIONS);
  drags.sessions = await dragScrollbar(page, sessions);
  await expect(sessions.locator(`[role=option][aria-posinset="${sessionTotal}"]`)).toBeVisible({ timeout: 20_000 });

  // History scrolls with the page: the page's scrollbar is the one dragged.
  await page.goto('/#/memory/history');
  const weeks = frame(page).locator('ol.hx-weeks.vlist');
  await expect(weeks).toBeVisible({ timeout: 30_000 });
  const content = page.locator('.content');
  drags.history = await dragScrollbar(page, content, { measured: true });
  const weekTotal = Number(await weeks.getAttribute('data-total'));
  await expect(weeks.locator(`li.hx-week[data-vindex="${weekTotal - 1}"]`)).toBeVisible({ timeout: 20_000 });
  report.drags = drags;
});

test('history: weeks scrolled to show their answer within a second; a slow week waits alone and a hung one says so', async ({ page }) => {
  test.setTimeout(180_000);
  await page.addInitScript(() => { (window as unknown as { __axReadTimeoutMs: number }).__axReadTimeoutMs = 2_000; });
  // While `holding`, every week read hangs for 4 s; how many hang at once is counted.
  let holding = false;
  let held = 0;
  let mostAtOnce = 0;
  const weekReads: string[] = [];
  await page.route('**/remote/tools/ax_history', async (route) => {
    const body = route.request().postData() ?? '';
    const since = /"since":"([0-9-]+)"/.exec(body)?.[1] ?? null;
    if (since) weekReads.push(since);
    if (since && holding) {
      held += 1;
      mostAtOnce = Math.max(mostAtOnce, held);
      await new Promise((r) => setTimeout(r, 4_000));
      held -= 1;
    }
    await route.continue().catch(() => undefined);
  });
  await connect(page);
  await page.goto('/#/memory/history');
  const weeks = frame(page).locator('ol.hx-weeks.vlist');
  await expect(weeks).toBeVisible({ timeout: 30_000 });
  await expect(weeks.locator('li.hx-week').first().locator('[aria-busy=true]')).toHaveCount(0, { timeout: 10_000 });
  const content = page.locator('.content');

  // Scroll down step by step through forty weeks: after every step the weeks in view show their
  // answer (no placeholder left) within a second.
  const timings: number[] = [];
  for (let step = 0; step < 60 && (await weeks.locator('li.hx-week[data-vindex="40"]').count()) === 0; step += 1) {
    await content.evaluate((el) => { el.scrollTop += 400; });
    const t0 = Date.now();
    await expect(weeks.locator('[aria-busy=true]')).toHaveCount(0, { timeout: 5_000 });
    timings.push(Date.now() - t0);
  }
  expect(await weeks.locator('li.hx-week[data-vindex="40"]').count(), 'scrolled forty weeks back').toBe(1);
  // Nine in ten steps within a second; a rare step may wait for the chat-folder scan ax makes
  // at most every 20 s.
  const sorted = [...timings].sort((x, y) => x - y);
  expect(sorted[Math.floor(sorted.length * 0.9)]!, 'ms until a scrolled-to week shows data (p90)').toBeLessThan(1_000);
  expect(sorted[sorted.length - 1]!, 'ms until a scrolled-to week shows data (slowest)').toBeLessThan(3_000);

  // Reads that hang: at most three at once, and past the time limit (2 s here) each week says so,
  // with Try again, never a placeholder for ever.
  holding = true;
  await content.evaluate((el) => { el.scrollTop = el.scrollHeight; });
  const failed = weeks.locator('.hx-week-failed');
  await expect(failed.first()).toBeVisible({ timeout: 8_000 });
  await expect(failed.first()).toContainText('No answer within 2 s');
  expect(mostAtOnce, 'week reads in flight at once').toBeLessThanOrEqual(3);
  holding = false;
  await failed.first().getByRole('button', { name: 'Try again' }).click();
  await expect(failed).toHaveCount(0, { timeout: 5_000 });

  // The end of the list says where history starts; no placeholder stays.
  await expect(frame(page).getByTestId('history-start')).toBeVisible({ timeout: 10_000 });
  await expect(frame(page).getByTestId('history-start')).toContainText('Start of history');
  await expect(weeks.locator('[aria-busy=true]')).toHaveCount(0, { timeout: 5_000 });
  report.historyWeeks = { msUntilData: timings, weekReads: weekReads.length, mostAtOnce };
});
