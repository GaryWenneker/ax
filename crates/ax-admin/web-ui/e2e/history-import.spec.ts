import fs from 'node:fs';
import path from 'node:path';
import { realpathSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
import { expect, test, type Page } from '@playwright/test';

// History › Import: the chats every agent keeps on this machine. Seeds 240 Gemini CLI chats and
// one Codex chat in the sandbox home, all in the alpha project, then: one card per agent with
// what is new, a preview whose virtual list reads only the window in view, the import with its
// progress, and a second look that finds nothing new.
//
//   AX_E2E_ADMIN_PORT=7351 AX_E2E_PLAYWRIGHT_ARGS="e2e/history-import.spec.ts" tools/ax-admin-e2e.sh AX AX_ADMIN
//
// AX_E2E_SCREENSHOTS=<dir> saves the cards and the preview for the docs.
test.describe.configure({ mode: 'serial' });

const env = (name: string): string => process.env[name] ?? '';
const ALPHA = env('AX_E2E_ALPHA_URL');
const ALPHA_DIR = env('AX_E2E_ALPHA_DIR');
const ADMIN_KEY = env('AX_E2E_ADMIN_KEY');
const SHOTS = env('AX_E2E_SCREENSHOTS');
const HOME = env('HOME');
const USAGE_DB = env('AX_USAGE_DB');
const GEMINI_CHATS = 240;
const NAME = 'Alpha import';

const frame = (page: Page) => page.locator('.page-frame:not([hidden])');

test.beforeAll(() => {
  // History reads also import new chats by themselves, throttled; hold that throttle so this
  // story sees the chats as new and imports them through the page.
  const usage = new DatabaseSync(USAGE_DB, { timeout: 15_000 });
  usage.exec('CREATE TABLE IF NOT EXISTS ax_chat_import_run (vendor TEXT PRIMARY KEY, last_run_ms INTEGER NOT NULL)');
  usage.prepare("INSERT OR REPLACE INTO ax_chat_import_run (vendor, last_run_ms) VALUES ('*auto', ?)").run(Date.now() + 3_600_000);
  usage.close();
  const project = realpathSync(ALPHA_DIR);
  const chats = path.join(HOME, '.gemini', 'tmp', 'alpha', 'chats');
  fs.mkdirSync(chats, { recursive: true });
  const day = Date.UTC(2026, 11, 1);
  const topics = ['the ledger rounding', 'invoice totals', 'the search index', 'release notes', 'the billing page', 'flaky tests'];
  for (let i = 0; i < GEMINI_CHATS; i += 1) {
    const at = (m: number) => new Date(day + i * 3_600_000 + m * 1000).toISOString();
    const topic = topics[i % topics.length];
    const lines = [
      { sessionId: `g-${i}`, projectHash: 'alpha', startTime: at(0), lastUpdated: at(60), directories: [project], kind: 'main' },
      { id: `u${i}`, timestamp: at(1), type: 'user', content: [{ text: `Look at ${topic} (${i})` }] },
      { id: `a${i}`, timestamp: at(5), type: 'gemini', content: [{ text: 'NOT_CHAT_THOUGHT', thought: true }, { text: `Checked ${topic}.` }] },
      { id: `v${i}`, timestamp: at(30), type: 'user', content: `Fix ${topic}` },
      { id: `b${i}`, timestamp: at(40), type: 'gemini', content: 'Fixed.' },
      { $set: { summary: `Chat ${String(i).padStart(3, '0')} about ${topic}` } },
    ];
    fs.writeFileSync(path.join(chats, `session-2026-12-01T00-00-${String(i).padStart(4, '0')}.jsonl`), lines.map((l) => JSON.stringify(l)).join('\n') + '\n');
  }
  // Never read: Gemini's sign-in file next to the chats.
  fs.writeFileSync(path.join(HOME, '.gemini', 'oauth_creds.json'), '{"access_token":"NOT_CHAT_TOKEN"}');
  const rollout = path.join(HOME, '.codex', 'sessions', '2026', '12', '02', 'rollout-2026-12-02T10-00-00-cx-e2e.jsonl');
  fs.mkdirSync(path.dirname(rollout), { recursive: true });
  fs.writeFileSync(rollout, [
    { timestamp: '2026-12-02T10:00:00Z', type: 'session_meta', payload: { id: 'cx-e2e', cwd: project } },
    { timestamp: '2026-12-02T10:00:01Z', type: 'event_msg', payload: { type: 'task_started', turn_id: 't1' } },
    { timestamp: '2026-12-02T10:00:02Z', type: 'event_msg', payload: { type: 'user_message', message: 'Add a dark mode toggle' } },
    { timestamp: '2026-12-02T10:00:09Z', type: 'event_msg', payload: { type: 'agent_message', message: 'The toggle is in the header.' } },
  ].map((l) => JSON.stringify(l)).join('\n') + '\n');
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

/** The ax_history calls the page makes, with their arguments. */
function watch(page: Page): Record<string, unknown>[] {
  const seen: Record<string, unknown>[] = [];
  page.on('request', (request) => {
    if (!request.url().endsWith('/tools/ax_history') || request.method() !== 'POST') return;
    try {
      const body = JSON.parse(request.postData() ?? '{}') as Record<string, unknown>;
      seen.push((body.arguments ?? body) as Record<string, unknown>);
    } catch { /* not JSON */ }
  });
  return seen;
}

test('agent chats: cards, a virtual preview, the import with progress, and nothing new the second time', async ({ page }) => {
  test.setTimeout(180_000);
  await connect(page);
  const calls = watch(page);
  await page.goto('/#/memory/history');
  await frame(page).getByRole('button', { name: 'Import chats' }).click();
  const drawer = page.getByRole('dialog', { name: 'Import chats' });
  const agents = drawer.getByTestId('history-import-agents');

  // One card per agent: Gemini and Codex have new chats, the others are not on this machine.
  const gemini = agents.locator('[data-vendor="gemini"]');
  await expect(gemini).toContainText(`${GEMINI_CHATS} new chats / 0 turns already indexed`, { timeout: 60_000 });
  await expect(gemini).toContainText(`${GEMINI_CHATS * 2} new turns`);
  await expect(agents.locator('[data-vendor="codex"]')).toContainText('1 new chat / 0 turns already indexed');
  await expect(agents.locator('[data-vendor="cursor-ide"]')).toContainText('Not on this machine');
  await expect(agents.locator('pre')).toContainText('ax history import --vendor all --dry-run');
  if (SHOTS) await drawer.screenshot({ path: `${SHOTS}/ax-admin-detail-history-import-agents.png` });

  // The preview: every chat in one list whose scrollbar spans all of them, read a window at a time.
  await agents.getByRole('button', { name: 'Preview' }).click();
  const modal = page.getByRole('dialog', { name: 'Preview: chats to import' });
  const list = modal.getByTestId('history-import-preview');
  await expect(list).toBeVisible({ timeout: 60_000 });
  await expect(list).toHaveAttribute('data-total', String(GEMINI_CHATS + 1));
  await expect(list.locator('[data-vindex]').first()).toContainText(/new turn/);
  const drawn = await list.locator('[data-vindex]').count();
  expect(drawn, 'only the rows in view are in the page').toBeLessThan(80);
  const [height, client] = await list.evaluate((el) => [el.scrollHeight, el.clientHeight]);
  expect(height, 'the scrollbar spans every chat at once').toBeGreaterThan(client * 3);
  if (SHOTS) await modal.screenshot({ path: `${SHOTS}/ax-admin-detail-history-import-preview.png` });
  // A drag to the end reaches the last chat.
  await expect(async () => {
    await list.evaluate((el) => { el.scrollTop = el.scrollHeight; });
    await expect(list.locator(`[data-vindex="${GEMINI_CHATS}"]`)).toContainText(/new turn/, { timeout: 1_000 });
  }).toPass({ timeout: 15_000 });
  const pages = calls.filter((c) => c.action === 'import_status' && typeof c.offset === 'number');
  expect(pages.length, 'pages read only for the windows shown').toBeGreaterThanOrEqual(2);
  expect(pages.every((c) => (c.limit as number) <= 100)).toBe(true);
  // Nothing was written by the preview.
  expect(calls.some((c) => c.action === 'import' && c.dryRun === false)).toBe(false);

  // Import from the preview: progress, then the report.
  await modal.getByRole('button', { name: 'Import these chats' }).click();
  await expect(modal).toBeHidden({ timeout: 10_000 });
  const status = agents.getByRole('status');
  await expect(status).toContainText(`Imported ${GEMINI_CHATS * 2 + 1} new turns`, { timeout: 90_000 });
  await expect(gemini).toContainText(`0 new chats / ${GEMINI_CHATS * 2} turns already indexed`, { timeout: 30_000 });
  await expect(agents.getByRole('button', { name: 'Nothing new to import' })).toBeDisabled();
  if (SHOTS) await drawer.screenshot({ path: `${SHOTS}/ax-admin-detail-history-import-done.png` });

  // No thought, tool or sign-in text became History.
  const body = await page.evaluate(async () => document.body.innerText);
  expect(body).not.toContain('NOT_CHAT');
});
